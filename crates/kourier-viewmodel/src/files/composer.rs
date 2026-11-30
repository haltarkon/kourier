//! The composer's file logic below the seam (X4c0): which strip belongs to which chat, the
//! pasted files and archives that are out with the core, the folder and location questions,
//! the answers that come back from worker threads and from the core, and the decision a press
//! of Send makes about the files. Moved from the Qt composer (`kourier-qt`'s
//! `controllers.rs`) with the same arithmetic for entry ids, the same order of effects and
//! the same notices.
//!
//! [`ComposerFiles`] is sans-IO. It never touches the disk, a thread, the core or a toolkit.
//! A call returns [`Changed`]: what the front-end shows again, the notices, and the work it
//! must run ([`FilesWork`]: look at files, count, list or pack a folder, stop jobs, delete
//! pasted files, ask the core for a plan). The front-end reports each result back by calling
//! the matching method, always on its own thread.
//!
//! The machine keeps one OPEN chat (what the Qt composer writes to) and parks the strips of
//! the other chats by conversation. The state of the two questions and of the caption is the
//! open chat's and ends with it, as it did in Qt.
//!
//! Paths and names are personal data: `Debug` prints neither (the types it holds say so).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use kourier_core::facade::FileRefusal;
use kourier_model::{ConversationId, MessageId};

use super::{
    ArchiveRule, Counted, FileFacts, FileRow, FileStrip, FolderCount, FolderJob, FolderQuestion,
    HandedFile, ListedFile, LocationAnswer, LocationOutcome, LocationPref, LocationQuestion,
    LocationSend, LocationSnapshot, PlanAnswer, PlanRequest, StripFile, StripRules, StripSummary,
    folder_added_notice, folder_empty_notice, folder_packed_notice, folder_unpacked_notice,
    folder_unreadable_notice, located_stayed_notice, refused_notice,
};
use crate::SourceError;
use crate::i18n::{trc, trnc};
use crate::source::{FinishedSend, RefusedSend, ReturnedFile, SendOutcome};

/// How many files a press of Send would take now under `pref`. Files held by the answer
/// [Don't Send] count under "Ask each time" (the press asks about them again) and "Always
/// send" (the press lets them go), or Send would be dead for a lone held file with no text
/// (U3); under "Never send" the located files (held or not) are out, and so is a press with
/// nothing else to send.
pub fn sendable_count(strip: &FileStrip, pref: LocationPref) -> usize {
    let leaving = strip.sendable().len();
    let held = strip.held_going();
    match pref {
        LocationPref::Never => {
            let unheld = strip.located().len().saturating_sub(held);
            leaving.saturating_sub(unheld)
        }
        LocationPref::Ask | LocationPref::Always => leaving + held,
    }
}

/// The files of a refused send as the strip takes them back: the ones the core named with
/// their reasons, and the others whole. `archive` says which are the archives Kourier made of
/// folders and whether one holds where it was taken (P1).
pub fn hand_back(
    files: Vec<ReturnedFile>,
    pasted: impl Fn(&PathBuf) -> bool,
    archive: impl Fn(&PathBuf) -> Option<bool>,
) -> (Vec<(HandedFile, FileRefusal)>, Vec<HandedFile>) {
    let mut marked = Vec::new();
    let mut whole = Vec::new();
    for file in files {
        let handed = HandedFile {
            pasted: pasted(&file.path),
            as_file: file.as_file,
            archive: archive(&file.path),
            path: file.path,
        };
        match file.reason {
            Some(reason) => marked.push((handed, reason)),
            None => whole.push(handed),
        }
    }
    (marked, whole)
}

/// The pasted files of sends the core has not answered yet. A pasted file (a clipboard image
/// written to the tmpfs paste directory) is Kourier's own copy: it must stay until the core
/// has copied it, and should not stay longer. The core says when: every `SendFiles` carries a
/// request id and ends with "stored" or with a refusal that names it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PastedOut {
    /// `(request, file)`, in sending order.
    files: Vec<(u64, PathBuf)>,
    /// The archives Kourier made of folders among them, with whether a file packed inside
    /// holds where it was taken (`StripFile::archive_made`). The core cannot look inside an
    /// archive and a refusal hands back only paths: this is what the file carries back into
    /// the strip, or the returned archive would leave unasked (P1).
    archives: HashMap<PathBuf, bool>,
}

impl PastedOut {
    /// Pasted files went out with `request`.
    pub fn sent(&mut self, request: u64, files: impl IntoIterator<Item = PathBuf>) {
        self.files.extend(files.into_iter().map(|f| (request, f)));
    }

    /// `request` took `sent`, the files that left the strip: the pasted ones (the archives of
    /// folders are among them) are tracked, and an archive keeps what its look found inside
    /// it, which a refusal of the request must hand back to the strip (P1).
    pub fn sent_from_strip(&mut self, request: u64, sent: &[StripFile]) {
        self.sent(
            request,
            sent.iter().filter(|f| f.pasted).map(|f| f.path.clone()),
        );
        for file in sent.iter().filter(|f| f.pasted) {
            if let Some(located) = file.archive_made() {
                self.archive(file.path.clone(), located);
            }
        }
    }

    /// `path`, a file of a request above, is the archive of a folder: `located` says a file
    /// packed inside holds where it was taken.
    fn archive(&mut self, path: PathBuf, located: bool) {
        self.archives.insert(path, located);
    }

    /// `Some(located)` when `path` is an archive of a folder that went out and is not over
    /// yet (ask before [`Self::refused`] forgets it).
    pub fn archive_of(&self, path: &PathBuf) -> Option<bool> {
        self.archives.get(path).copied()
    }

    /// Forgets archives whose files are no longer tracked.
    fn forget_archives(&mut self) {
        let files = &self.files;
        self.archives
            .retain(|path, _| files.iter().any(|(_, f)| f == path));
    }

    /// The core refused `request`. The files in `returning` go back to the composer, which
    /// looks after them again; the others went out again with `resent` and wait for that
    /// request now. Returns the files nobody needs any more (none, unless a file neither
    /// came back nor was sent again).
    pub fn refused(
        &mut self,
        request: u64,
        returning: &HashSet<PathBuf>,
        resent: Option<u64>,
    ) -> Vec<PathBuf> {
        let mut gone = Vec::new();
        self.files.retain_mut(|(of, path)| {
            if *of != request {
                return true;
            }
            if returning.contains(path) {
                return false;
            }
            match resent {
                Some(again) => {
                    *of = again;
                    true
                }
                None => {
                    gone.push(path.clone());
                    false
                }
            }
        });
        self.forget_archives();
        gone
    }

    /// `request` is over. Returns the files to delete: all of the request when the core has
    /// stored its messages (it has its own copies) or refused it (what came back was taken
    /// out by [`Self::refused`]); none when the answer was lost with lagged events, because
    /// the core may still be copying. Those are forgotten here and go when the app exits.
    pub fn finished(&mut self, request: u64, outcome: SendOutcome) -> Vec<PathBuf> {
        let mut gone = Vec::new();
        self.files.retain(|(of, path)| {
            if *of != request {
                return true;
            }
            if outcome != SendOutcome::Unknown {
                gone.push(path.clone());
            }
            false
        });
        self.forget_archives();
        gone
    }

    /// Whether nothing waits.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Takes over what `other` waits for (a strip that went away while its sends were not
    /// answered: the hub keeps the files until the core answers).
    pub fn absorb(&mut self, other: PastedOut) {
        self.files.extend(other.files);
        self.archives.extend(other.archives);
    }
}

/// The strip of a chat that is not open: its files stay with the chat when the user looks at
/// another one and are there again on the way back (pasted files among them stay on disk that
/// long). Split view moves it between composers ([`ComposerFiles::take_parked`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatFiles {
    strip: FileStrip,
}

impl ChatFiles {
    /// A chat's files.
    pub fn new(strip: FileStrip) -> Self {
        Self { strip }
    }

    /// The strip.
    pub fn strip(&self) -> &FileStrip {
        &self.strip
    }

    /// The strip, by value.
    pub fn into_strip(self) -> FileStrip {
        self.strip
    }
}

/// What the front-end must do next. It runs each item in order and reports back through the
/// matching method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesWork {
    /// Look at these files (`(entry, path)`; metadata and the picture sniff, off the UI
    /// thread). The answer is [`ComposerFiles::facts_ready`].
    Look(Vec<(u64, PathBuf)>),
    /// Count the folder `path` (entry `id`). The answer is [`ComposerFiles::folder_done`]
    /// with [`FolderResult::Counted`], with [`ComposerFiles::folder_progress`] on the way.
    Count {
        /// The strip entry.
        id: u64,
        /// The folder.
        path: PathBuf,
    },
    /// List the files of a folder the user wants in the list ([`FolderResult::Listed`]).
    List(FolderJob),
    /// Pack these folders as archives, one after the other ([`FolderResult::Packed`]).
    Pack(Vec<FolderJob>),
    /// Stop the folder work of these entries: they left their list.
    Stop(Vec<u64>),
    /// Delete these pasted files (and archives): nobody needs them any more.
    Release(Vec<PathBuf>),
    /// Ask the core what it makes of this selection (the plan of the chat's files).
    Plan(ConversationId, PlanRequest),
}

/// Something the machine wants the front-end to log (the viewmodel has no logger).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderWarn {
    /// A folder could not be packed (the error's text).
    Pack(String),
    /// A folder could not be read (the error's text).
    Read(String),
}

/// What changed, and what to do about it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// Work to run, in order.
    pub work: Vec<FilesWork>,
    /// The open strip changed: call [`ComposerFiles::publish`].
    pub publish: bool,
    /// Only the folder question may have changed: call [`ComposerFiles::question`].
    pub question: bool,
    /// The location question was closed (the chat went, or the answer was taken).
    pub location_closed: bool,
    /// Set the notice to this (an empty text clears it).
    pub notice: Option<String>,
    /// Set the error to this (an empty text clears it).
    pub error: Option<String>,
    /// A refused send brought its quote back: open this reply when none is set.
    pub reply: Option<MessageId>,
    /// To log.
    pub warnings: Vec<FolderWarn>,
}

/// What a press of Send does with the files of the open list (decided by
/// [`ComposerFiles::send`], the part of Send that needs no toolkit).
#[derive(Debug)]
pub enum SendStep {
    /// No file goes and none is held for its location: the text goes by itself (files the
    /// network cannot take hold nothing back).
    Text,
    /// The location question is open: the press does nothing (F6; Return repeats).
    Busy,
    /// A verdict is pending, or a quote cannot go with the files: the hint says why.
    Wait,
    /// "Ask each time" and files would leave with their location: the question is asked,
    /// nothing goes yet.
    Ask(LocationQuestion),
    /// Every file that would go is held for its location ("Never send"): NOTHING goes, the
    /// text stays (a caption written for that photo must not leave alone; BQ2, F7(1)).
    Held,
    /// Send these.
    Files(LocationSend),
}

/// What the answer to the location question came to.
#[derive(Debug)]
pub enum LocationStep {
    /// No question stood: nothing happened, nothing is remembered.
    NoQuestion,
    /// What the question was about moved: nothing goes and nothing is remembered; the
    /// question about what stands now is in it (none when nothing needs asking).
    Stale(Option<LocationQuestion>),
    /// Nothing goes: the files were held and the notice says so.
    Nothing,
    /// Send these.
    Send(LocationSend),
}

impl LocationStep {
    /// Whether the answer did something (the dialog stores "Remember my choice" only then).
    pub fn applied(&self) -> bool {
        matches!(self, Self::Nothing | Self::Send(_))
    }
}

/// Why folder work failed (the toolkit-free form of the app's `FolderError`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderFailure {
    /// It was stopped (the entry left, or was asked to).
    Cancelled,
    /// The folder holds no file to pack.
    Empty,
    /// The disk is full.
    Full,
    /// Anything else (the text of the error, for the log).
    Other(String),
}

/// What packing a folder wrote (the toolkit-free form of the app's `Packed`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackedFolder {
    /// The size of the archive.
    pub bytes_out: u64,
    /// A file packed holds where it was taken.
    pub located: bool,
    /// Files that could not be read when their turn came.
    pub missing: u64,
}

/// What a finished folder job says to the machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderResult {
    /// A folder was counted.
    Counted(Result<FolderCount, FolderFailure>),
    /// Its files were listed.
    Listed(Result<(Vec<ListedFile>, FolderCount), FolderFailure>),
    /// Its archive was written (at this path; an empty path when no place was reserved).
    Packed(PathBuf, Result<PackedFolder, FolderFailure>),
}

/// What the front-end reads from the source and the settings before it shows the strip.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    /// The setting "Files with location data" (without a running app: "Ask each time").
    pub pref: LocationPref,
    /// What the open chat takes as one plain file.
    pub rule: ArchiveRule,
}

/// What the folder question looks like now compared with what is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestionChange {
    /// As shown.
    Same,
    /// No question stands now.
    Closed,
    /// This question, at this step.
    Show {
        /// The question (boxed: the enum would be as large as the question for the other two).
        question: Box<FolderQuestion>,
        /// The user is at its second step.
        confirming: bool,
    },
}

/// The open strip as the front-end shows it.
pub struct Published {
    /// The rows.
    pub rows: Vec<FileRow>,
    /// Counts publishes: the list model's generation.
    pub generation: u64,
    /// The summary.
    pub summary: StripSummary,
    /// What a press of Send would take now (0 while a quote cannot go with the files).
    pub sendable: usize,
    /// The core's plan for this selection is in.
    pub planned: bool,
    /// The folder question.
    pub question: QuestionChange,
}

/// The composer's file state for one front-end.
#[derive(Debug)]
pub struct ComposerFiles {
    /// The conversation the strip's files are for (the open one); `0`: none.
    open: ConversationId,
    strip: FileStrip,
    /// The files waiting in the chats that are not open.
    parked: HashMap<ConversationId, ChatFiles>,
    /// How many strips were made: each gets its own range of entry ids and serials, so the
    /// answer to a question about one chat's files never fits another chat's strip.
    strips_made: u64,
    /// The quoted message (`> 0`) the next send would carry.
    reply_to: i64,
    /// The text area holds a text (the caption of the files).
    has_text: bool,
    /// The caption, kept only while it is longer than one message of the chat carries: the
    /// plan then depends on its text.
    long_caption: Option<String>,
    /// Counts publishes.
    generation: u64,
    /// Pasted files of sends the core has not answered yet.
    pasted_out: PastedOut,
    /// The question about the open list's folders, and whether the user is at its second
    /// step (adding very many files is asked about once more).
    asked: Option<FolderQuestion>,
    confirming: bool,
    /// The step that is shown with `asked`.
    shown_confirming: bool,
    /// What the open location question was asked about, with the text of the press (F3,
    /// BQ-R1); `None` while none is open.
    location_asked: Option<LocationSnapshot>,
}

impl Default for ComposerFiles {
    fn default() -> Self {
        Self {
            open: ConversationId(0),
            strip: FileStrip::new(),
            parked: HashMap::new(),
            strips_made: 0,
            reply_to: 0,
            has_text: false,
            long_caption: None,
            generation: 0,
            pasted_out: PastedOut::default(),
            asked: None,
            confirming: false,
            shown_confirming: false,
            location_asked: None,
        }
    }
}

/// The name of a file made from a pasted picture.
pub fn pasted_name() -> String {
    format!(
        "{}.png",
        trc(
            "@item:intext name of a file made from a pasted picture",
            "Pasted image"
        )
    )
}

/// Not a refusal of a file: a link to something on the web is no file to send.
pub fn skipped_notice(skipped: usize) -> String {
    trnc(
        "@info:status after files were dropped, %1 how many items",
        "%1 dropped item is not a file on this computer and was left out.",
        "%1 dropped items are not files on this computer and were left out.",
        skipped as u64,
    )
}

/// Entries that are folders among `files`: their jobs stop.
fn stop_files(out: &mut Changed, files: &[StripFile]) {
    let ids: Vec<u64> = files
        .iter()
        .filter(|f| f.folder.is_some())
        .map(|f| f.id)
        .collect();
    if !ids.is_empty() {
        out.work.push(FilesWork::Stop(ids));
    }
}

/// The pasted files among `files` are deleted.
fn release_files(out: &mut Changed, files: &[StripFile]) {
    let paths: Vec<PathBuf> = files
        .iter()
        .filter(|f| f.pasted)
        .map(|f| f.path.clone())
        .collect();
    if !paths.is_empty() {
        out.work.push(FilesWork::Release(paths));
    }
}

impl ComposerFiles {
    /// No file, no chat.
    pub fn new() -> Self {
        Self::default()
    }

    /// The conversation the strip is for (`0`: none).
    pub fn open_chat(&self) -> ConversationId {
        self.open
    }

    /// The open strip.
    pub fn strip(&self) -> &FileStrip {
        &self.strip
    }

    /// The open strip, to change (the fixture pages' folder answers).
    pub fn strip_mut(&mut self) -> &mut FileStrip {
        &mut self.strip
    }

    /// The pasted files of sends the core has not answered, taken out (the machine is going
    /// away; the hub waits for the answers in its place).
    pub fn take_pasted_out(&mut self) -> PastedOut {
        std::mem::take(&mut self.pasted_out)
    }

    /// The folder question as last shown.
    pub fn asked(&self) -> Option<&FolderQuestion> {
        self.asked.as_ref()
    }

    /// The location question is open.
    pub fn location_asking(&self) -> bool {
        self.location_asked.is_some()
    }

    /// How many chats that are not open have files waiting.
    pub fn parked_chats(&self) -> usize {
        self.parked.len()
    }

    /// The quoted message of the next send (`0`: none). Call it whenever the reply changes,
    /// before the call that replans.
    pub fn set_reply(&mut self, reply_to: i64) {
        self.reply_to = reply_to;
    }

    /// Split view: the strips of this composer count entry ids and serials from `origin` up
    /// (the second composer's range is disjoint from the first's).
    pub fn set_origin(&mut self, origin: u64) {
        self.strips_made = origin;
        self.strip = FileStrip::starting_at(origin << 32);
    }

    /// Split view: takes the files parked for `conversation` out (they follow the chat to the
    /// other pane's composer).
    pub fn take_parked(&mut self, conversation: ConversationId) -> Option<ChatFiles> {
        self.parked.remove(&conversation)
    }

    /// Split view: parks `files` for `conversation` ([`Self::switch`] then takes it as the
    /// open list).
    pub fn give_parked(&mut self, conversation: ConversationId, files: ChatFiles) {
        self.parked.insert(conversation, files);
    }

    /// A strip for a chat that has none yet, with entry ids and serials of its own.
    fn fresh_strip(&mut self) -> FileStrip {
        self.strips_made += 1;
        FileStrip::starting_at(self.strips_made << 32)
    }

    /// Makes `conversation` the one the composer writes to. The files waiting for the chat
    /// that is left stay with it, and the ones that waited for the new chat are the open
    /// list again. Returns the files that were dropped: without a chat (`0`) there is
    /// nowhere to keep them.
    fn switch_to(&mut self, conversation: ConversationId) -> Vec<StripFile> {
        let old = self.open;
        if old == conversation {
            return Vec::new();
        }
        let mut leaving = std::mem::take(&mut self.strip);
        let dropped = if old.0 == 0 {
            leaving.clear()
        } else {
            if !leaving.is_empty() {
                self.parked.insert(old, ChatFiles::new(leaving));
            }
            Vec::new()
        };
        self.strip = match self.parked.remove(&conversation) {
            Some(waiting) => waiting.strip,
            None => self.fresh_strip(),
        };
        self.open = conversation;
        // The text area tells what it holds for the new chat.
        self.long_caption = None;
        // The location question was about the chat that is left: it closes with nothing
        // sent, and the text stays there as its draft (F6).
        self.location_asked = None;
        dropped
    }

    /// The list of `conversation`: the open one, or the one that waits for a chat that is
    /// not open (made now when that chat has none). What arrives for a chat after the user
    /// went on to another one (a pasted picture that was still being written, the files of
    /// a refused send) goes to the chat it was for, never to the one that happens to be
    /// open.
    fn strip_of(&mut self, conversation: ConversationId) -> &mut FileStrip {
        if conversation == self.open {
            return &mut self.strip;
        }
        let made = &mut self.strips_made;
        &mut self
            .parked
            .entry(conversation)
            .or_insert_with(|| {
                *made += 1;
                ChatFiles::new(FileStrip::starting_at(*made << 32))
            })
            .strip
    }

    /// The list that holds entry `id`: the open one or one that waits for another chat
    /// (a job on a folder goes on when the user looks at another chat).
    fn strip_with(&mut self, id: u64) -> Option<(&mut FileStrip, bool)> {
        if self.strip.contains(id) {
            return Some((&mut self.strip, true));
        }
        self.parked
            .values_mut()
            .find(|files| files.strip.contains(id))
            .map(|files| (&mut files.strip, false))
    }

    /// The strip changed: show it, ask the core what it makes of the selection and read the
    /// sizes that are not known yet.
    fn strip_changed(&mut self, out: &mut Changed) {
        out.publish = true;
        self.replan_into(out);
        let wanted = self.strip.unsized_files();
        if !wanted.is_empty() {
            out.work.push(FilesWork::Look(wanted));
        }
        self.count_new_folders(out);
    }

    /// Counts the folders nobody has counted yet, in every list.
    fn count_new_folders(&mut self, out: &mut Changed) {
        let mut fresh = self.strip.take_new_folders();
        for files in self.parked.values_mut() {
            fresh.extend(files.strip.take_new_folders());
        }
        out.work.extend(
            fresh
                .into_iter()
                .map(|(id, path)| FilesWork::Count { id, path }),
        );
    }

    /// The context of the plan (caption, quote) is told to the strip, and the plan is asked
    /// for unless its answer for this selection is in.
    fn replan_into(&mut self, out: &mut Changed) {
        if self
            .strip
            .set_caption(self.has_text, self.long_caption.clone(), self.reply_to > 0)
        {
            out.publish = true;
        }
        if self.open.0 != 0
            && let Some(request) = self.strip.plan_request()
        {
            out.work.push(FilesWork::Plan(self.open, request));
        }
    }

    /// Asks the core how the files would be sent, unless its answer for this selection is in.
    pub fn replan(&mut self) -> Changed {
        let mut out = Changed::default();
        self.replan_into(&mut out);
        out
    }

    /// Shows the strip as it is: the rows, the counts, the summary, and whether the folder
    /// question changed.
    pub fn publish(&mut self, facts: &Facts) -> Published {
        // (The rows say what the setting does with a located file.)
        self.strip.set_location_pref(facts.pref);
        let rows = self.strip.rows();
        let summary = self.strip.summary();
        let sendable = sendable_count(&self.strip, facts.pref);
        let planned = self.strip.planned();
        let can_send = self.strip.can_send();
        self.generation += 1;
        Published {
            rows,
            generation: self.generation,
            summary,
            // What a send would take now: nothing while a quote cannot go with the files.
            sendable: if can_send { sendable } else { 0 },
            planned,
            question: self.question(facts.rule),
        }
    }

    /// The question about the folders that wait in the open list (nothing while a folder is
    /// still being counted, or none waits), compared with what is shown.
    pub fn question(&mut self, rule: ArchiveRule) -> QuestionChange {
        let question = self.strip.folder_question(rule);
        // The second step is about one set of folders: another set starts at the first.
        let same = |a: &Option<FolderQuestion>, b: &Option<FolderQuestion>| {
            a.as_ref().map(|q| &q.ids) == b.as_ref().map(|q| &q.ids)
        };
        let confirming = self.confirming && same(&question, &self.asked);
        let unchanged = question == self.asked && confirming == self.shown_confirming;
        self.confirming = confirming;
        self.shown_confirming = confirming;
        if unchanged {
            return QuestionChange::Same;
        }
        self.asked.clone_from(&question);
        match question {
            Some(question) => QuestionChange::Show {
                question: Box::new(question),
                confirming,
            },
            None => QuestionChange::Closed,
        }
    }

    /// The answer to the question about the folders: `add` (the files inside join the
    /// list; when they are very many, this asks once more and the next `add` does it),
    /// `zip` (each folder is packed into one archive), `back` (from the second question to
    /// the first) or `cancel` (the folders leave the list).
    pub fn answer_folders(&mut self, answer: &str) -> Changed {
        let mut out = Changed::default();
        let Some(question) = self.asked.clone() else {
            return out;
        };
        match answer {
            "add" if question.large && !self.confirming => {
                self.confirming = true;
                out.question = true;
            }
            "add" => {
                let jobs = self.strip.answer_add();
                self.confirming = false;
                out.work.extend(jobs.into_iter().map(FilesWork::List));
                out.publish = true;
            }
            "zip" if question.can_zip => {
                let jobs = self.strip.answer_zip();
                self.confirming = false;
                out.work.push(FilesWork::Pack(jobs));
                out.publish = true;
            }
            "back" => {
                self.confirming = false;
                out.question = true;
            }
            "cancel" => {
                self.confirming = false;
                if self.strip.answer_cancel() > 0 {
                    self.strip_changed(&mut out);
                } else {
                    out.question = true;
                }
            }
            _ => {}
        }
        out
    }

    /// How far the work on folder `id` is: its count so far, or (a packing) the bytes
    /// written in `so_far.bytes`.
    pub fn folder_progress(&mut self, id: u64, so_far: FolderCount) -> Changed {
        let mut out = Changed::default();
        if let Some((strip, open)) = self.strip_with(id) {
            let changed =
                strip.folder_counting(id, so_far) || strip.folder_packing(id, so_far.bytes);
            out.publish = changed && open;
        }
        out
    }

    /// The work on folder `id` ended.
    pub fn folder_done(&mut self, id: u64, done: FolderResult) -> Changed {
        let mut out = Changed::default();
        // What the user is told (only about the open chat's list; another chat's list
        // shows the result when it is opened).
        let mut notice = None;
        let mut orphan = None;
        let mut warning = None;
        let (changed, open) = {
            let Some((strip, open)) = self.strip_with(id) else {
                // The entry left its list while the work ran: an archive made for it goes.
                if let FolderResult::Packed(path, Ok(_)) = done {
                    out.work.push(FilesWork::Release(vec![path]));
                }
                return out;
            };
            let folder = strip
                .files()
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    trc("@item:intext name of a folder without a name", "Folder").into_owned()
                });
            let changed = match done {
                FolderResult::Counted(Ok(count)) => match strip.folder_counted(id, count) {
                    Counted::Empty(folder) => {
                        notice = Some(folder_empty_notice(&folder, &count));
                        true
                    }
                    Counted::Asking => true,
                    Counted::Gone => false,
                },
                FolderResult::Listed(Ok((files, count))) => {
                    let added = strip.folder_listed(id, files);
                    notice = Some(folder_added_notice(&folder, added, &count));
                    true
                }
                FolderResult::Packed(path, Ok(packed)) => {
                    if strip.folder_packed(id, path.clone(), packed.bytes_out, packed.located) {
                        let text = folder_packed_notice(&folder, packed.missing);
                        notice = (!text.is_empty()).then_some(text);
                        true
                    } else {
                        orphan = Some(path);
                        false
                    }
                }
                // Stopped because the entry left, or was asked to: nothing to say.
                FolderResult::Counted(Err(FolderFailure::Cancelled))
                | FolderResult::Listed(Err(FolderFailure::Cancelled))
                | FolderResult::Packed(_, Err(FolderFailure::Cancelled)) => false,
                FolderResult::Packed(_, Err(FolderFailure::Empty)) => {
                    notice = Some(folder_empty_notice(&folder, &FolderCount::default()));
                    strip.remove_id(id).is_some()
                }
                FolderResult::Packed(_, Err(e)) => {
                    let (full, text) = match e {
                        FolderFailure::Full => (true, String::new()),
                        FolderFailure::Other(text) => (false, text),
                        _ => (false, String::new()),
                    };
                    warning = Some(FolderWarn::Pack(text));
                    notice = Some(folder_unpacked_notice(&folder, full));
                    strip.remove_id(id).is_some()
                }
                FolderResult::Counted(Err(e)) | FolderResult::Listed(Err(e)) => {
                    let text = match e {
                        FolderFailure::Other(text) => text,
                        _ => String::new(),
                    };
                    warning = Some(FolderWarn::Read(text));
                    notice = Some(folder_unreadable_notice(&folder));
                    strip.remove_id(id).is_some()
                }
            };
            (changed, open)
        };
        out.warnings.extend(warning);
        if let Some(path) = orphan {
            out.work.push(FilesWork::Release(vec![path]));
        }
        if !open {
            return out;
        }
        if changed {
            self.strip_changed(&mut out);
        }
        out.notice = notice;
        out
    }

    /// What a worker thread found about the files arrived. A file without a size
    /// (unreadable, a socket) is not looked at again: the core's plan says what is wrong
    /// with it. A folder among them becomes a folder entry, is left out of the plan and is
    /// counted now.
    pub fn facts_ready(&mut self, facts: &[(u64, FileFacts)]) -> Changed {
        let mut out = Changed::default();
        // (Also for a list the user has left meanwhile: an entry is known by its id.)
        for files in self.parked.values_mut() {
            files.strip.set_facts(facts);
        }
        if self.strip.set_facts(facts) {
            out.publish = true;
            // A folder among them is no file: the plan is about the files only.
            self.replan_into(&mut out);
        }
        self.count_new_folders(&mut out);
        out
    }

    /// The core's answer to a plan request arrived (an answer for another serial changes
    /// nothing).
    pub fn plan_ready(&mut self, answer: &PlanAnswer) -> Changed {
        Changed {
            publish: self.strip.apply_plan(answer),
            ..Changed::default()
        }
    }

    /// The core could not answer the plan request with this serial.
    pub fn plan_failed(&mut self, serial: u64) -> Changed {
        Changed {
            publish: self.strip.plan_unavailable(serial),
            ..Changed::default()
        }
    }

    /// What the open conversation's network says about files (types some client will not
    /// save): the list passes it on beside the files it is about.
    pub fn set_rules(&mut self, rules: StripRules) -> Changed {
        let mut out = Changed::default();
        if self.strip.set_rules(rules) {
            out.publish = true;
        } else {
            // What the chat takes as one file may be known only now.
            out.question = true;
        }
        out
    }

    /// The conversation the composer writes to changed. The files waiting for the chat that
    /// is left stay with it, and the ones that waited for the new chat are there again.
    /// `rules` are the new chat's. Nothing changes when it is the open chat already.
    /// `rules` is what the new chat's network says about files; `None` (no source) keeps the
    /// rules the new chat's strip already has, as before the move.
    pub fn switch(&mut self, conversation: ConversationId, rules: Option<StripRules>) -> Changed {
        let mut out = Changed::default();
        if self.open == conversation {
            return out;
        }
        let dropped = self.switch_to(conversation);
        // (`switch_to` dropped the location question with the chat.)
        out.location_closed = true;
        stop_files(&mut out, &dropped);
        release_files(&mut out, &dropped);
        // (The second step of a question does not follow to another chat.)
        self.confirming = false;
        if let Some(rules) = rules {
            self.strip.set_rules(rules);
        }
        self.strip_changed(&mut out);
        out
    }

    /// `from` was merged into `into` (§3.3), whether or not either is the open chat: the
    /// files that waited for `from` go on waiting for `into`, and when both had files
    /// waiting, the two lists become one (the survivor's files first).
    pub fn merge(&mut self, from: ConversationId, into: ConversationId) -> Changed {
        let mut out = Changed::default();
        if self.merged(from, into) {
            self.strip_changed(&mut out);
        }
        out
    }

    /// Whether the open list changed.
    fn merged(&mut self, from: ConversationId, into: ConversationId) -> bool {
        if from == into || from.0 == 0 || into.0 == 0 {
            return false;
        }
        if self.open == from {
            // The open chat goes on under the surviving id, joined by what waited there.
            self.open = into;
            match self.parked.remove(&into) {
                Some(mut waiting) => {
                    waiting.strip.absorb(std::mem::take(&mut self.strip));
                    self.strip = waiting.strip;
                    true
                }
                None => false,
            }
        } else if let Some(moving) = self.parked.remove(&from) {
            if self.open == into {
                self.strip.absorb(moving.strip);
                true
            } else {
                match self.parked.entry(into) {
                    std::collections::hash_map::Entry::Occupied(mut there) => {
                        there.get_mut().strip.absorb(moving.strip);
                    }
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(moving);
                    }
                }
                false
            }
        } else {
            false
        }
    }

    /// `conversation` is gone for good (the user deleted the chat): the files that waited
    /// for it are dropped.
    pub fn forget(&mut self, conversation: ConversationId) -> Changed {
        let mut out = Changed::default();
        let open = self.open == conversation;
        let mut files = self
            .parked
            .remove(&conversation)
            .map(|mut parked| parked.strip.clear())
            .unwrap_or_default();
        if open {
            files.extend(self.strip.clear());
        }
        stop_files(&mut out, &files);
        release_files(&mut out, &files);
        if open && !files.is_empty() {
            self.strip_changed(&mut out);
        }
        out
    }

    /// Adds files to the strip of the open conversation.
    pub fn add(&mut self, paths: Vec<PathBuf>, pasted: bool) -> Changed {
        let mut out = Changed::default();
        if self.strip.add(paths, pasted) > 0 {
            self.strip_changed(&mut out);
        }
        out
    }

    /// A pasted picture was written for `conversation`, the chat that was open when the user
    /// pasted. It joins that chat's list, also when the user has gone on to another chat
    /// meanwhile: it is there when that chat is opened.
    pub fn add_pasted(&mut self, conversation: ConversationId, path: PathBuf) -> Changed {
        let mut out = Changed::default();
        let open = self.open == conversation;
        let added = self.strip_of(conversation).add([path], true);
        if open && added > 0 {
            self.strip_changed(&mut out);
        }
        out
    }

    /// Removes entry `index` of the strip (a pasted file is deleted).
    pub fn remove(&mut self, index: usize) -> Changed {
        let mut out = Changed::default();
        let Some(file) = self.strip.remove(index) else {
            return out;
        };
        // (A folder that is being counted, listed or packed: that work stops.)
        stop_files(&mut out, std::slice::from_ref(&file));
        release_files(&mut out, std::slice::from_ref(&file));
        self.strip_changed(&mut out);
        out
    }

    /// Empties the strip (pasted files are deleted).
    pub fn clear(&mut self) -> Changed {
        let mut out = Changed::default();
        let files = self.strip.clear();
        if files.is_empty() {
            return out;
        }
        stop_files(&mut out, &files);
        release_files(&mut out, &files);
        self.strip_changed(&mut out);
        out
    }

    /// Chooses how entry `index` of the strip is sent: as the file it is, or as what it holds.
    pub fn set_as_file(&mut self, index: usize, as_file: bool) -> Changed {
        let mut out = Changed::default();
        if self.strip.set_as_file(index, as_file) {
            self.strip_changed(&mut out);
        }
        out
    }

    /// The text area holds a text or not (the caption of the files).
    pub fn set_has_text(&mut self, has_text: bool) -> Changed {
        if self.has_text == has_text {
            return Changed::default();
        }
        self.has_text = has_text;
        if !has_text {
            self.long_caption = None;
        }
        self.replan()
    }

    /// What the text area holds (told when it rests). Only a caption longer than one message
    /// of the chat carries (`max_text_bytes`) is kept: it goes first as several messages,
    /// and the plan counts them from its text.
    pub fn set_caption(&mut self, text: &str, max_text_bytes: Option<usize>) -> Changed {
        let has_text = !text.trim().is_empty();
        let long = max_text_bytes
            .is_some_and(|max| text.trim().len() > max)
            .then(|| text.to_owned());
        if self.has_text == has_text && self.long_caption == long {
            return Changed::default();
        }
        self.has_text = has_text;
        self.long_caption = long;
        self.replan()
    }

    /// What a press of Send with `text` in `conversation` does with the open list's files
    /// under `pref`. Holding files for their location ("Never send") or letting held ones go
    /// ("Always send") is done here; nothing is sent.
    pub fn send(
        &mut self,
        conversation: ConversationId,
        text: &str,
        pref: LocationPref,
    ) -> SendStep {
        if self.location_asked.is_some() {
            return SendStep::Busy;
        }
        if self.strip.sendable().is_empty() && self.strip.located().is_empty() {
            return SendStep::Text;
        }
        if !self.strip.can_send() {
            return SendStep::Wait;
        }
        let reply = (self.reply_to > 0).then_some(self.reply_to);
        let located = self.strip.located();
        match pref {
            LocationPref::Ask => {
                if let Some((question, asked)) =
                    self.strip.location_question(conversation.0, text, reply)
                {
                    self.location_asked = Some(asked);
                    return SendStep::Ask(question);
                }
            }
            LocationPref::Never => {
                self.strip.hold(&located);
            }
            LocationPref::Always => {
                self.strip.release(&located);
            }
        }
        let paths = self.strip.sendable();
        if paths.is_empty() {
            return SendStep::Held;
        }
        SendStep::Files(LocationSend {
            paths,
            as_file: self.strip.sendable_as_file(),
            with_location: self.strip.sendable_with_location(pref),
            text: text.to_owned(),
        })
    }

    /// The notice after a press of Send that ended in [`SendStep::Held`] or an answer that
    /// held files: what stayed behind.
    pub fn held_notice(&self) -> String {
        located_stayed_notice(self.strip.summary().held)
    }

    /// The hint of the strip, said after a Send that has to wait.
    pub fn hint(&self) -> String {
        self.strip.summary().hint
    }

    /// The source took the request `request` (`SendFiles` of the files of a
    /// [`SendStep::Files`]): the files that left the strip go, those that cannot go and
    /// those held stay. Call [`Self::set_reply`] with `0` first: the quote went with them.
    pub fn sent(&mut self, request: u64) -> Changed {
        let mut out = Changed::default();
        let sent = self.strip.take_sendable();
        // (Folders that are not files or an archive yet stay too; they were not refused,
        // and their rows say where they stand.)
        let summary = self.strip.summary();
        // The core copies the pasted ones first: they are deleted when it says the request
        // is over (`sends_finished`).
        self.pasted_out.sent_from_strip(request, &sent);
        self.strip_changed(&mut out);
        // What stayed behind is said once more where the user looks after a send.
        let notice = [
            refused_notice(summary.refused, sent.len(), true),
            located_stayed_notice(summary.held),
        ]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
        out.error = Some(String::new());
        out.notice = Some(notice);
        out
    }

    /// The source refused the send of files: an empty request says nothing, any other error
    /// is shown.
    pub fn send_failed(&mut self, error: &SourceError) -> Changed {
        let mut out = Changed::default();
        if !matches!(error, SourceError::Empty) {
            out.error = Some(error.to_string());
        }
        out
    }

    /// The user answered the location question: `send` (Send with Location) or `hold`
    /// (Don't Send). It applies to what the question was asked about: when that moved
    /// meanwhile, nothing goes and the question is asked again about what stands now.
    pub fn answer_location(&mut self, answer: LocationAnswer) -> (LocationStep, Changed) {
        let mut out = Changed::default();
        let Some(asked) = self.location_asked.take() else {
            return (LocationStep::NoQuestion, out);
        };
        out.location_closed = true;
        let conversation = self.open.0;
        let reply = (self.reply_to > 0).then_some(self.reply_to);
        // ("Remember my choice" is stored by the dialog through Settings, F1.)
        let outcome = self
            .strip
            .answer_location(&asked, conversation, reply, answer, false);
        let step = match outcome {
            LocationOutcome::Stale => {
                out.publish = true;
                let again = self
                    .strip
                    .location_question(conversation, asked.text(), reply);
                let question = again.map(|(question, snapshot)| {
                    self.location_asked = Some(snapshot);
                    question
                });
                LocationStep::Stale(question)
            }
            LocationOutcome::Nothing { .. } => {
                out.publish = true;
                out.notice = Some(self.held_notice());
                LocationStep::Nothing
            }
            LocationOutcome::Send { send, .. } => LocationStep::Send(send),
        };
        (step, out)
    }

    /// The dialog was closed without an answer and Send is pressed again: the question no
    /// longer stands. Nothing is sent, held or remembered; the next Send asks anew about what
    /// stands then (with the text of that press). Whether a question stood.
    pub fn dismiss_location(&mut self) -> bool {
        self.location_asked.take().is_some()
    }

    /// Sends of files ended: the pasted files made for them are deleted once the core has
    /// its own copies (or will never take them).
    pub fn sends_finished(&mut self, finished: &[FinishedSend]) -> Changed {
        let mut out = Changed::default();
        if self.pasted_out.is_empty() {
            return out;
        }
        let mut gone = Vec::new();
        for send in finished {
            gone.extend(self.pasted_out.finished(send.request, send.outcome));
        }
        if !gone.is_empty() {
            out.work.push(FilesWork::Release(gone));
        }
        out
    }

    /// Files of a `SendFiles` the core did not take. The ones it named come back marked with
    /// their reasons (the others went out without them). A request refused as a whole comes
    /// back with its quote, unless the user is already composing something else in that chat
    /// (`editing`, or files already waiting). Files for a chat that is not open go back into
    /// that chat's list: they are there, with their reasons, when the user opens it.
    /// `is_pasted` says which of them a paste made.
    pub fn restore_refused(
        &mut self,
        refused: RefusedSend,
        open: ConversationId,
        editing: bool,
        is_pasted: impl Fn(&PathBuf) -> bool,
    ) -> Changed {
        let mut out = Changed::default();
        let named = refused.files.iter().any(|f| f.reason.is_some());
        let here = refused.conv == open;
        let busy = !named && here && (!self.strip.is_empty() || editing);
        let returning: HashSet<PathBuf> = if busy {
            HashSet::new()
        } else {
            refused.paths().cloned().collect()
        };
        // The pasted files of the request: what comes back belongs to a list again, what
        // went out again waits for that request, anything else is no longer needed.
        // (Asked before `refused` forgets them.)
        let archives: HashMap<PathBuf, bool> = refused
            .paths()
            .filter_map(|p| {
                self.pasted_out
                    .archive_of(p)
                    .map(|located| (p.clone(), located))
            })
            .collect();
        let mut gone = self
            .pasted_out
            .refused(refused.request, &returning, refused.resent_request);
        if busy {
            // Not restored: pasted files of that send are no longer needed.
            gone.extend(refused.paths().cloned());
        }
        if !gone.is_empty() {
            out.work.push(FilesWork::Release(gone));
        }
        if busy {
            return out;
        }
        let (conv, reply) = (refused.conv, refused.reply_to);
        let (marked, whole) = hand_back(refused.files, is_pasted, |p| archives.get(p).copied());
        {
            let strip = self.strip_of(conv);
            strip.restore_refused(marked);
            strip.add_handed(whole);
        }
        if !here {
            return out;
        }
        self.strip_changed(&mut out);
        out.reply = reply;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use kourier_core::facade::FilesPreview;
    use kourier_model::{AttachmentKind, FilePlan};

    use AttachmentKind::{File as Doc, Image, Video};

    const SEVEN: ConversationId = ConversationId(7);
    const NINE: ConversationId = ConversationId(9);

    fn chat(n: i64) -> ConversationId {
        ConversationId(n)
    }

    /// The core's plan for the open list: each file its own message, `location` its verdicts.
    fn plan_located(c: &mut ComposerFiles, kinds: &[AttachmentKind], location: &[bool]) {
        let preview = FilesPreview {
            kinds: kinds.iter().map(|k| Some(*k)).collect(),
            refused: Vec::new(),
            plan: FilePlan {
                lead_text: false,
                caption_messages: 0,
                messages: (0..kinds.len()).map(|i| vec![i]).collect(),
                reply_unsendable: false,
            },
            location: location.to_vec(),
            unread_metadata: vec![false; kinds.len()],
        };
        let serial = c.strip.serial();
        assert!(c.strip.apply_plan(&PlanAnswer { serial, preview }));
    }

    /// A composer for chat 7 whose list holds `names`, planned with `location`.
    fn composer_with(names: &[&str], kinds: &[AttachmentKind], location: &[bool]) -> ComposerFiles {
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add(
            names.iter().map(|n| PathBuf::from(format!("/t/{n}"))),
            false,
        );
        plan_located(&mut c, kinds, location);
        c
    }

    fn names(strip: &FileStrip) -> Vec<String> {
        strip.files().iter().map(|f| f.name.clone()).collect()
    }

    #[test]
    fn a_send_while_the_location_question_is_open_does_nothing() {
        let mut c = composer_with(&["trip.mp4", "notes.pdf"], &[Video, Doc], &[true, false]);
        let SendStep::Ask(question) = c.send(SEVEN, "Look", LocationPref::Ask) else {
            panic!("Ask each time asks first");
        };
        assert_eq!(question.title, "Send It Anyway?");
        assert!(c.location_asking());
        // Return repeats, a second click: nothing goes, nothing changes, the question stays.
        for pref in [LocationPref::Ask, LocationPref::Always, LocationPref::Never] {
            assert!(matches!(c.send(SEVEN, "Look", pref), SendStep::Busy));
        }
        assert!(c.location_asking());
        assert_eq!(c.strip.len(), 2);
        assert!(c.strip.files().iter().all(|f| !f.held));
        // The answer applies to the snapshot; after it, Send works again.
        let (step, changed) = c.answer_location(LocationAnswer::Send);
        let LocationStep::Send(send) = step else {
            panic!("Send with Location sends");
        };
        assert!(changed.location_closed);
        assert_eq!(send.with_location, [true, false]);
        assert_eq!(send.text, "Look");
        assert!(!c.location_asking());
    }

    #[test]
    fn another_chat_drops_the_location_question() {
        let mut c = composer_with(&["trip.mp4"], &[Video], &[true]);
        assert!(matches!(
            c.send(SEVEN, "Look", LocationPref::Ask),
            SendStep::Ask(_)
        ));
        let changed = c.switch(NINE, Some(StripRules::default()));
        assert!(
            !c.location_asking() && changed.location_closed,
            "the question closes with its chat"
        );
        // Back in chat 7 the file waits as it was (nothing sent, nothing held), and Send asks
        // again.
        c.switch(SEVEN, Some(StripRules::default()));
        assert_eq!(c.strip.len(), 1);
        assert!(!c.strip.files()[0].held);
        assert!(matches!(
            c.send(SEVEN, "Look", LocationPref::Ask),
            SendStep::Ask(_)
        ));
    }

    #[test]
    fn never_send_keeps_a_lone_located_file_and_its_caption() {
        let mut c = composer_with(&["IMG_0001.jpg"], &[Image], &[true]);
        // Nothing goes: not the photo, and not the caption written for it (BQ2, F7(1)).
        assert!(matches!(
            c.send(SEVEN, "Our street", LocationPref::Never),
            SendStep::Held
        ));
        assert!(c.strip.files()[0].held);
        // Pressed again with the photo held: still nothing, never the text alone.
        assert!(matches!(
            c.send(SEVEN, "Our street", LocationPref::Never),
            SendStep::Held
        ));
        assert_eq!(c.strip.summary().held, 1);
        // With another file the rest goes and the photo stays.
        let mut c = composer_with(
            &["IMG_0001.jpg", "notes.pdf"],
            &[Image, Doc],
            &[true, false],
        );
        let SendStep::Files(send) = c.send(SEVEN, "Our street", LocationPref::Never) else {
            panic!("the other file goes");
        };
        assert_eq!(send.paths, [PathBuf::from("/t/notes.pdf")]);
        assert_eq!(send.with_location, [false]);
        assert_eq!(send.text, "Our street");
        // A list of files the network refused only (none goes, none held): the text goes.
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        assert!(matches!(
            c.send(SEVEN, "Hi", LocationPref::Never),
            SendStep::Text
        ));
    }

    #[test]
    fn always_send_flags_every_file_that_goes() {
        let mut c = composer_with(
            &["trip.mp4", "notes.pdf", "IMG_0001.jpg"],
            &[Video, Doc, Image],
            &[true, false, true],
        );
        // A file held by an earlier Don't Send goes too once the setting says always.
        let first = c.strip.files()[2].id;
        c.strip.hold(&[first]);
        let SendStep::Files(send) = c.send(SEVEN, "", LocationPref::Always) else {
            panic!("Always send sends without a question");
        };
        assert_eq!(send.paths.len(), 3);
        assert_eq!(send.with_location, [true, true, true], "F16: every file");
        assert!(!c.location_asking());
        // Under Ask nothing is flagged without the answer; a list without located files does
        // not ask.
        let mut c = composer_with(&["notes.pdf"], &[Doc], &[false]);
        let SendStep::Files(send) = c.send(SEVEN, "", LocationPref::Ask) else {
            panic!("nothing to ask about");
        };
        assert_eq!(send.with_location, [false]);
        // A verdict not in yet: Send waits.
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add([PathBuf::from("/t/new.mp4")], false);
        assert!(matches!(
            c.send(SEVEN, "", LocationPref::Always),
            SendStep::Wait
        ));
    }

    #[test]
    fn the_setting_reaches_the_strips_form() {
        // The conversion from the app's setting is the front-end's (its test is there); here:
        // without a running app the facts say "Ask each time", and publishing hands the
        // setting to the strip's rows.
        assert_eq!(Facts::default().pref, LocationPref::Ask);
        let mut c = composer_with(&["trip.mp4"], &[Video], &[true]);
        let ask = c.publish(&Facts::default());
        assert_eq!(ask.sendable, 1);
        let never = c.publish(&Facts {
            pref: LocationPref::Never,
            ..Facts::default()
        });
        assert_eq!(never.sendable, 0, "Never send keeps the located file");
        assert_eq!(never.generation, ask.generation + 1);
    }

    #[test]
    fn a_pasted_file_stays_until_the_core_answers_its_send() {
        let p = |name: &str| PathBuf::from(format!("/run/paste/{name}"));
        let mut out = PastedOut::default();
        out.sent(1, [p("a.png"), p("b.png")]);
        out.sent(2, [p("c.png")]);
        // Hundreds of files, or a few large ones, take the core as long as they take: nothing
        // is deleted by time. Another request's answer leaves these alone.
        assert_eq!(out.finished(7, SendOutcome::Stored), Vec::<PathBuf>::new());
        // Stored: the core has its own copies, the pasted ones go.
        assert_eq!(
            out.finished(1, SendOutcome::Stored),
            vec![p("a.png"), p("b.png")]
        );
        assert_eq!(out.finished(1, SendOutcome::Stored), Vec::<PathBuf>::new());
        // An answer lost with lagged events: the core may still be copying, so the file
        // stays on disk; it is only no longer tracked.
        assert_eq!(out.finished(2, SendOutcome::Unknown), Vec::<PathBuf>::new());
        assert!(out.is_empty());
    }

    #[test]
    fn what_arrives_late_goes_to_the_chat_it_was_for() {
        let p = |name: &str| PathBuf::from(format!("/t/{name}"));
        let mut c = ComposerFiles::default();
        assert!(c.switch_to(SEVEN).is_empty());
        c.strip.add([p("a.png")], false);
        // The user pastes a picture in chat 7 and opens chat 9 before it is written.
        assert!(c.switch_to(NINE).is_empty());
        assert!(c.strip.is_empty(), "chat 9 has its own, empty list");
        c.strip.add([p("for-nine.pdf")], false);
        assert_eq!(c.strip_of(SEVEN).add([p("pasted.png")], true), 1);
        assert_eq!(names(&c.strip), ["for-nine.pdf"], "not in the open chat");
        // Back in chat 7 both are there, the pasted one marked as such (it is deleted
        // when it leaves the list).
        assert!(c.switch_to(SEVEN).is_empty());
        assert_eq!(names(&c.strip), ["a.png", "pasted.png"]);
        assert!(c.strip.files()[1].pasted && !c.strip.files()[0].pasted);
        // Chat 9 kept its own; a chat left with nothing waiting keeps no list.
        assert_eq!(c.parked.len(), 1);
        c.strip.clear();
        assert!(c.switch_to(NINE).is_empty());
        assert_eq!(names(&c.strip), ["for-nine.pdf"]);
        assert!(c.parked.is_empty());
        // For the open chat it is the open list; for a chat without a list one is made,
        // with ids of its own (an answer about one chat's file never fits another's).
        assert_eq!(c.strip_of(NINE).len(), 1);
        c.strip_of(chat(11)).add([p("late.png")], true);
        let (here, there) = (c.strip.files()[0].id, c.strip_of(chat(11)).files()[0].id);
        assert_ne!(here >> 32, there >> 32);
        // Without a chat there is nowhere to keep files: they are handed back to be dropped.
        assert!(c.switch_to(chat(0)).is_empty());
        c.strip.add([p("nowhere.png")], true);
        let dropped = c.switch_to(chat(11));
        assert_eq!(dropped.len(), 1);
        assert!(dropped[0].pasted);
        assert_eq!(names(&c.strip), ["late.png"]);
    }

    #[test]
    fn files_waiting_for_a_merged_chat_follow_the_merge_and_two_lists_join() {
        let p = |name: &str| PathBuf::from(format!("/t/{name}"));
        // Chats 7 and 9 have files waiting; chat 11 is the open one, with none.
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add([p("seven.pdf")], false);
        c.switch_to(NINE);
        c.strip.add([p("nine-a.png"), p("nine-b.png")], true);
        c.switch_to(chat(11));
        assert_eq!(c.parked.len(), 2);

        // 7 is merged into 9, neither is open: 9's list has its own files first, then 7's.
        // The open list is not touched.
        assert!(!c.merge(SEVEN, NINE).publish);
        assert!(
            !c.parked.contains_key(&SEVEN),
            "nothing waits for a chat that is gone"
        );
        assert_eq!(
            names(&c.parked[&NINE].strip),
            ["nine-a.png", "nine-b.png", "seven.pdf"]
        );
        assert!(
            c.parked[&NINE].strip.files()[0].pasted && !c.parked[&NINE].strip.files()[2].pasted
        );
        assert!(c.strip.is_empty());
        // The entries are the same ones (answers by id still find them), in one list.
        let ids: Vec<u64> = c.parked[&NINE].strip.files().iter().map(|f| f.id).collect();
        assert_eq!(
            ids.iter().collect::<HashSet<_>>().len(),
            3,
            "no two entries share an id"
        );
        assert!(c.strip_with(ids[2]).is_some_and(|(_, open)| !open));

        // 9 is merged into the open chat 11, which has a file of its own by now: one list,
        // the open chat's file first. That list changed.
        c.strip.add([p("eleven.txt")], false);
        assert!(c.merge(NINE, chat(11)).publish);
        assert_eq!(
            names(&c.strip),
            ["eleven.txt", "nine-a.png", "nine-b.png", "seven.pdf"]
        );
        assert!(c.parked.is_empty());
        assert_eq!(c.open, chat(11));
        assert!(c.strip_with(ids[2]).is_some_and(|(_, open)| open));

        // The open chat itself is merged away, into a chat with nothing waiting: its list
        // goes on under the surviving id, unchanged.
        assert!(!c.merge(chat(11), chat(20)).publish);
        assert_eq!(c.open, chat(20));
        assert_eq!(names(&c.strip).len(), 4);
        // ... and into a chat that has files waiting: joined, the survivor's first.
        c.switch_to(chat(30));
        c.strip.add([p("thirty.png")], false);
        c.switch_to(chat(20));
        assert!(c.merge(chat(20), chat(30)).publish);
        assert_eq!(c.open, chat(30));
        assert_eq!(
            names(&c.strip),
            [
                "thirty.png",
                "eleven.txt",
                "nine-a.png",
                "nine-b.png",
                "seven.pdf"
            ]
        );
        assert!(c.parked.is_empty(), "one list for the one chat");
        // A chat that only gets a new id while nothing else waits for it keeps its list,
        // and coming back to the surviving chat finds it.
        c.switch_to(chat(40));
        assert!(!c.merge(chat(30), chat(31)).publish);
        assert_eq!(names(&c.parked[&chat(31)].strip).len(), 5);
        c.switch_to(chat(31));
        assert_eq!(names(&c.strip).len(), 5);
        // Merges that are about nothing change nothing.
        assert!(!c.merge(chat(31), chat(31)).publish);
        assert!(!c.merge(chat(0), chat(31)).publish && !c.merge(chat(31), chat(0)).publish);
        assert!(!c.merge(chat(77), chat(78)).publish);
        assert_eq!((c.open, c.parked.len()), (chat(31), 0));
    }

    #[test]
    fn work_on_a_folder_stops_when_its_entry_leaves() {
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add(
            [PathBuf::from("/t/Folder"), PathBuf::from("/t/a.png")],
            false,
        );
        let (folder, file) = (c.strip.files()[0].id, c.strip.files()[1].id);
        c.strip.set_facts(&[(
            folder,
            FileFacts {
                size: None,
                picture: false,
                folder: true,
            },
        )]);
        // A file that leaves stops nothing.
        let gone = c.strip.remove_id(file).expect("the file");
        let mut out = Changed::default();
        stop_files(&mut out, std::slice::from_ref(&gone));
        assert!(out.work.is_empty());
        // The folder leaves: its job is told to stop, and only its job.
        let gone = c.strip.remove_id(folder).expect("the folder");
        stop_files(&mut out, std::slice::from_ref(&gone));
        assert_eq!(out.work, [FilesWork::Stop(vec![folder])]);
        // Through the machine: removing the folder entry says so too.
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add([PathBuf::from("/t/Folder")], false);
        let id = c.strip.files()[0].id;
        c.strip.set_facts(&[(
            id,
            FileFacts {
                size: None,
                picture: false,
                folder: true,
            },
        )]);
        let changed = c.remove(0);
        assert!(changed.work.contains(&FilesWork::Stop(vec![id])));
        assert!(changed.publish);
    }

    #[test]
    fn pasted_files_of_a_refused_send_follow_where_they_went() {
        let p = |name: &str| PathBuf::from(format!("/run/paste/{name}"));
        let mut out = PastedOut::default();
        out.sent(1, [p("good.png"), p("bad.png"), p("also-good.png")]);
        // The core named one file: it is back in the list (the list looks after it), the
        // others went out again as request 2 and must stay until that one is answered.
        let back: HashSet<PathBuf> = [p("bad.png")].into();
        assert_eq!(out.refused(1, &back, Some(2)), Vec::<PathBuf>::new());
        assert_eq!(out.finished(1, SendOutcome::Refused), Vec::<PathBuf>::new());
        assert_eq!(
            out.finished(2, SendOutcome::Stored),
            vec![p("good.png"), p("also-good.png")]
        );
        assert!(out.is_empty());
        // A request refused as a whole: everything comes back, nothing is deleted.
        out.sent(3, [p("x.png")]);
        let back: HashSet<PathBuf> = [p("x.png")].into();
        assert_eq!(out.refused(3, &back, None), Vec::<PathBuf>::new());
        assert!(out.is_empty());
        // Refused and not taken back (the user composes something else): no longer needed.
        out.sent(4, [p("y.png")]);
        assert_eq!(out.refused(4, &HashSet::new(), None), vec![p("y.png")]);
        assert!(out.is_empty());
    }

    #[test]
    fn a_held_file_counts_under_ask_and_always_but_not_under_never() {
        // U3: a lone located video, no text, answered Don't Send: Send must stay possible.
        let mut c = composer_with(&["trip.mp4"], &[Video], &[true]);
        assert_eq!(sendable_count(&c.strip, LocationPref::Ask), 1);
        assert_eq!(sendable_count(&c.strip, LocationPref::Never), 0);
        let ids = c.strip.located();
        c.strip.hold(&ids);
        assert_eq!(sendable_count(&c.strip, LocationPref::Ask), 1);
        assert_eq!(sendable_count(&c.strip, LocationPref::Always), 1);
        assert_eq!(sendable_count(&c.strip, LocationPref::Never), 0);
        // The next press asks again under Ask, and under Always lets it go, flagged.
        assert!(matches!(
            c.send(SEVEN, "", LocationPref::Ask),
            SendStep::Ask(_)
        ));
        assert!(c.dismiss_location());
        let SendStep::Files(send) = c.send(SEVEN, "", LocationPref::Always) else {
            panic!("Always lets the held file go");
        };
        assert_eq!(send.with_location, [true]);
        // Under Never it stays and nothing goes.
        let mut c = composer_with(&["trip.mp4"], &[Video], &[true]);
        let ids = c.strip.located();
        c.strip.hold(&ids);
        assert!(matches!(
            c.send(SEVEN, "", LocationPref::Never),
            SendStep::Held
        ));
        // Next to a plain file: both count under Ask.
        let mut c = composer_with(&["trip.mp4", "b.pdf"], &[Video, Doc], &[true, false]);
        let ids = c.strip.located();
        c.strip.hold(&ids);
        assert_eq!(sendable_count(&c.strip, LocationPref::Ask), 2);
    }

    #[test]
    fn a_refused_archive_comes_back_saying_what_is_inside_it() {
        // P1: through the strip, the returned archive's next plan says true and Send asks.
        let archives: HashMap<PathBuf, bool> = [(PathBuf::from("/t/Raw footage.zip"), true)].into();
        let returned = |name: &str, reason| ReturnedFile {
            path: PathBuf::from(format!("/t/{name}")),
            as_file: false,
            reason,
        };
        let (marked, whole) = hand_back(
            vec![
                returned("Raw footage.zip", None),
                returned("notes.pdf", None),
                returned("other.zip", Some(FileRefusal::Unreadable)),
            ],
            |_| false,
            |p| archives.get(p).copied(),
        );
        assert_eq!(whole.len(), 2);
        assert_eq!(whole[0].archive, Some(true));
        assert_eq!(whole[1].archive, None);
        assert_eq!(marked[0].0.archive, None);
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add_handed(whole);
        plan_located(&mut c, &[Doc, Doc], &[false, false]);
        assert_eq!(c.strip.located().len(), 1, "the archive is asked about");
        assert!(matches!(
            c.send(SEVEN, "", LocationPref::Ask),
            SendStep::Ask(_)
        ));
        // Under Never it is held; the PDF goes alone.
        assert!(c.dismiss_location());
        let SendStep::Files(send) = c.send(SEVEN, "", LocationPref::Never) else {
            panic!("the other file goes");
        };
        assert_eq!(send.paths, [PathBuf::from("/t/notes.pdf")]);
        assert!(c.strip.files().iter().any(|f| f.archive && f.held));
    }

    #[test]
    fn an_archive_of_a_folder_is_remembered_until_its_request_is_over() {
        // P1: the core hands back paths only; the archive's "location inside" is kept here.
        let p = |name: &str| PathBuf::from(format!("/run/paste/{name}"));
        let mut out = PastedOut::default();
        let mut strip = FileStrip::new();
        let handed = |name: &str, archive| HandedFile {
            path: p(name),
            pasted: true,
            as_file: false,
            archive,
        };
        strip.add_handed([
            handed("a.zip", Some(true)),
            handed("b.zip", Some(false)),
            handed("c.png", None),
        ]);
        out.sent_from_strip(1, &strip.take_sendable());
        assert_eq!(out.archive_of(&p("a.zip")), Some(true));
        assert_eq!(out.archive_of(&p("b.zip")), Some(false));
        assert_eq!(out.archive_of(&p("c.png")), None);
        // Refused, `a.zip` comes back (asked before `refused`); `b.zip` went out again as
        // request 2 and stays known until that is over, even if that one is refused too.
        let back: HashSet<PathBuf> = [p("a.zip")].into();
        assert_eq!(out.refused(1, &back, Some(2)), Vec::<PathBuf>::new());
        assert_eq!(out.archive_of(&p("a.zip")), None, "it is the strip's now");
        assert_eq!(out.archive_of(&p("b.zip")), Some(false));
        let back: HashSet<PathBuf> = [p("b.zip"), p("c.png")].into();
        assert_eq!(out.archive_of(&p("b.zip")), Some(false));
        assert_eq!(out.refused(2, &back, None), Vec::<PathBuf>::new());
        assert_eq!(out.archive_of(&p("b.zip")), None);
        // A finished request forgets its archives.
        strip.add_handed([handed("d.zip", Some(true))]);
        out.sent_from_strip(3, &strip.take_sendable());
        assert_eq!(out.finished(3, SendOutcome::Stored), vec![p("d.zip")]);
        assert_eq!(out.archive_of(&p("d.zip")), None);
    }

    // ---- new in X4c0 ----

    #[test]
    fn two_machines_with_different_origins_never_share_an_entry_id() {
        let mut a = ComposerFiles::default();
        let mut b = ComposerFiles::default();
        // The side composer's range (`1 << 24`) and a pool slot's (`slot << 24`).
        a.set_origin(1 << 24);
        b.set_origin(2 << 24);
        for c in [&mut a, &mut b] {
            c.switch_to(SEVEN);
            c.strip.add(["/t/a", "/t/b"].map(PathBuf::from), false);
            c.switch_to(NINE);
            c.strip.add(["/t/c"].map(PathBuf::from), false);
        }
        let ids = |c: &ComposerFiles| -> HashSet<u64> {
            let mut all: HashSet<u64> = c.strip.files().iter().map(|f| f.id).collect();
            for p in c.parked.values() {
                all.extend(p.strip.files().iter().map(|f| f.id));
            }
            all
        };
        let (ia, ib) = (ids(&a), ids(&b));
        assert_eq!(ia.len(), 3);
        assert!(ia.is_disjoint(&ib), "no id in both machines");
        // The same origin counts the same ids: the arithmetic is the old one.
        let mut same = ComposerFiles::default();
        same.set_origin(1 << 24);
        same.switch_to(SEVEN);
        same.strip.add(["/t/a", "/t/b"].map(PathBuf::from), false);
        let expected = a
            .parked
            .get(&SEVEN)
            .map(|p| p.strip.files().iter().map(|f| f.id).collect::<Vec<_>>())
            .unwrap();
        assert_eq!(
            same.strip.files().iter().map(|f| f.id).collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn leaving_a_chat_keeps_a_full_strip_and_drops_an_empty_one() {
        let mut c = ComposerFiles::default();
        c.switch(SEVEN, Some(StripRules::default()));
        c.switch(NINE, Some(StripRules::default()));
        assert!(c.parked.is_empty(), "an empty strip is not kept");
        c.add(vec![PathBuf::from("/t/a.pdf")], false);
        c.switch(SEVEN, Some(StripRules::default()));
        assert_eq!(c.parked_chats(), 1);
        assert_eq!(names(&c.parked[&NINE].strip), ["a.pdf"]);
    }

    #[test]
    fn a_plan_answer_for_another_serial_changes_nothing() {
        let mut c = composer_with(&["a.pdf"], &[Doc], &[false]);
        let stale = FilesPreview {
            kinds: vec![Some(Doc)],
            refused: Vec::new(),
            plan: FilePlan {
                lead_text: false,
                caption_messages: 0,
                messages: vec![vec![0]],
                reply_unsendable: false,
            },
            location: vec![true],
            unread_metadata: vec![false],
        };
        let serial = c.strip.serial() + 1;
        let changed = c.plan_ready(&PlanAnswer {
            serial,
            preview: stale,
        });
        assert_eq!(changed, Changed::default());
        assert!(c.strip.located().is_empty());
        assert_eq!(c.plan_failed(serial), Changed::default());
    }

    #[test]
    fn a_send_with_the_plan_not_answered_waits() {
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.add(vec![PathBuf::from("/t/a.pdf")], false);
        assert!(matches!(
            c.send(SEVEN, "x", LocationPref::Ask),
            SendStep::Wait
        ));
    }

    #[test]
    fn a_stale_location_answer_asks_again_about_what_stands() {
        let mut c = composer_with(&["trip.mp4"], &[Video], &[true]);
        assert!(matches!(
            c.send(SEVEN, "Look", LocationPref::Ask),
            SendStep::Ask(_)
        ));
        // The list moved while the question stood.
        c.add(vec![PathBuf::from("/t/b.pdf")], false);
        plan_located(&mut c, &[Video, Doc], &[true, false]);
        let (step, changed) = c.answer_location(LocationAnswer::Send);
        assert!(!step.applied());
        let LocationStep::Stale(Some(question)) = step else {
            panic!("asks again");
        };
        assert!(!question.title.is_empty());
        assert!(c.location_asking(), "the new question stands");
        assert!(changed.publish && changed.location_closed);
        // No question: the answer is nothing.
        c.dismiss_location();
        let (step, _) = c.answer_location(LocationAnswer::Hold);
        assert!(matches!(step, LocationStep::NoQuestion));
    }

    #[test]
    fn an_archive_for_an_entry_that_left_is_released_and_a_taken_one_is_not() {
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        let archive = PathBuf::from("/run/archives/Docs.zip");
        // Nobody is waiting for entry 999: the archive goes.
        let changed = c.folder_done(
            999,
            FolderResult::Packed(archive.clone(), Ok(PackedFolder::default())),
        );
        assert_eq!(changed.work, [FilesWork::Release(vec![archive.clone()])]);
        assert!(!changed.publish);
        // A failure of an entry that left says nothing and releases nothing.
        let changed = c.folder_done(
            999,
            FolderResult::Packed(PathBuf::new(), Err(FolderFailure::Full)),
        );
        assert_eq!(changed, Changed::default());
        // The entry is there: the archive is its file now, nothing is released.
        c.strip.add([PathBuf::from("/t/Docs")], false);
        let id = c.strip.files()[0].id;
        c.strip.set_facts(&[(
            id,
            FileFacts {
                size: None,
                picture: false,
                folder: true,
            },
        )]);
        c.folder_done(
            id,
            FolderResult::Counted(Ok(FolderCount {
                files: 2,
                bytes: 10,
                ..FolderCount::default()
            })),
        );
        let jobs = c.strip.answer_zip();
        assert_eq!(jobs.len(), 1);
        let changed = c.folder_done(
            id,
            FolderResult::Packed(
                archive.clone(),
                Ok(PackedFolder {
                    bytes_out: 7,
                    ..PackedFolder::default()
                }),
            ),
        );
        assert!(changed.publish);
        assert!(
            !changed
                .work
                .iter()
                .any(|w| matches!(w, FilesWork::Release(_)))
        );
        assert!(
            c.strip
                .files()
                .iter()
                .any(|f| f.path == archive && f.pasted)
        );
    }

    #[test]
    fn a_folder_that_cannot_be_read_leaves_the_list_with_a_notice_and_a_warning() {
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add([PathBuf::from("/t/Docs")], false);
        let id = c.strip.files()[0].id;
        c.strip.set_facts(&[(
            id,
            FileFacts {
                size: None,
                picture: false,
                folder: true,
            },
        )]);
        let changed = c.folder_done(
            id,
            FolderResult::Counted(Err(FolderFailure::Other("denied".into()))),
        );
        assert!(c.strip.is_empty());
        assert!(changed.publish);
        assert_eq!(changed.warnings, [FolderWarn::Read("denied".into())]);
        assert_eq!(
            changed.notice,
            Some(folder_unreadable_notice("Docs")),
            "the folder is named"
        );
    }

    #[test]
    fn a_sent_request_takes_the_files_and_tracks_the_pasted_ones() {
        let mut c = composer_with(&["a.pdf"], &[Doc], &[false]);
        c.strip.add_handed([HandedFile {
            path: PathBuf::from("/run/paste/p.png"),
            pasted: true,
            as_file: false,
            archive: None,
        }]);
        plan_located(&mut c, &[Doc, Image], &[false, false]);
        let changed = c.sent(5);
        assert!(c.strip.is_empty());
        assert_eq!(changed.error, Some(String::new()));
        assert_eq!(changed.notice, Some(String::new()));
        assert!(changed.publish);
        // The pasted file waits for the core, then goes.
        let finished = [FinishedSend {
            request: 5,
            conv: SEVEN,
            outcome: SendOutcome::Stored,
        }];
        let changed = c.sends_finished(&finished);
        assert_eq!(
            changed.work,
            [FilesWork::Release(vec![PathBuf::from("/run/paste/p.png")])]
        );
        assert_eq!(c.sends_finished(&finished), Changed::default());
        // An empty request says nothing; another error is shown.
        assert_eq!(c.send_failed(&SourceError::Empty), Changed::default());
    }

    #[test]
    fn a_refused_whole_request_comes_back_unless_the_user_is_composing() {
        let refused = |conv| RefusedSend {
            conv,
            request: 3,
            files: vec![ReturnedFile {
                path: PathBuf::from("/t/a.pdf"),
                as_file: false,
                reason: None,
            }],
            reply_to: Some(MessageId(42)),
            resent: 0,
            resent_request: None,
        };
        // The chat is open and empty: the file and the quote come back.
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        let changed = c.restore_refused(refused(SEVEN), SEVEN, false, |_| false);
        assert_eq!(names(&c.strip), ["a.pdf"]);
        assert_eq!(changed.reply, Some(MessageId(42)));
        assert!(changed.publish);
        // The user composes something else there (the strip is not empty): nothing is
        // restored and nothing is left behind.
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.add(vec![PathBuf::from("/t/other.pdf")], false);
        let changed = c.restore_refused(refused(SEVEN), SEVEN, false, |_| false);
        assert_eq!(names(&c.strip), ["other.pdf"]);
        assert_eq!(changed.reply, None);
        // A chat that is not open gets the file in its own list.
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        let changed = c.restore_refused(refused(NINE), SEVEN, false, |_| false);
        assert!(c.strip.is_empty());
        assert_eq!(names(&c.parked[&NINE].strip), ["a.pdf"]);
        assert!(!changed.publish && changed.reply.is_none());
    }

    #[test]
    fn the_folder_question_asks_twice_for_very_many_files() {
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add([PathBuf::from("/t/Big")], false);
        let id = c.strip.files()[0].id;
        c.strip.set_facts(&[(
            id,
            FileFacts {
                size: None,
                picture: false,
                folder: true,
            },
        )]);
        // Nothing asked, nothing answered.
        assert_eq!(c.answer_folders("add"), Changed::default());
        c.folder_done(
            id,
            FolderResult::Counted(Ok(FolderCount {
                files: 100_000,
                bytes: 1,
                ..FolderCount::default()
            })),
        );
        let QuestionChange::Show {
            question,
            confirming,
        } = c.question(ArchiveRule::default())
        else {
            panic!("the question stands");
        };
        assert!(!confirming);
        assert!(question.large, "100 000 files are a large add");
        // The first add asks once more, the second does it.
        assert!(c.answer_folders("add").question);
        assert!(matches!(
            c.question(ArchiveRule::default()),
            QuestionChange::Show {
                confirming: true,
                ..
            }
        ));
        let done = c.answer_folders("add");
        assert!(matches!(done.work[..], [FilesWork::List(_)]) && done.publish);
    }

    #[test]
    fn the_moved_strings_keep_their_words() {
        assert_eq!(pasted_name(), "Pasted image.png");
        assert_eq!(
            skipped_notice(1),
            "1 dropped item is not a file on this computer and was left out."
        );
        assert_eq!(
            skipped_notice(3),
            "3 dropped items are not files on this computer and were left out."
        );
        let mut c = ComposerFiles::default();
        c.switch_to(SEVEN);
        c.strip.add([PathBuf::from("/")], false);
        let id = c.strip.files()[0].id;
        c.strip.set_facts(&[(
            id,
            FileFacts {
                size: None,
                picture: false,
                folder: true,
            },
        )]);
        let changed = c.folder_done(id, FolderResult::Counted(Err(FolderFailure::Empty)));
        // (A nameless folder is called "Folder" in the notice.)
        assert!(changed.notice.is_some_and(|n| n.contains("Folder")));
    }
}
