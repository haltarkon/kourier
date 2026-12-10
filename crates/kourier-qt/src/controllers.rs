//! Controllers without rows: composer, login and settings (§8.4).

use std::path::PathBuf;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};

use cxx_qt::{CxxQtThread, CxxQtType, Threading};
use cxx_qt_lib::{QList, QMap, QMapPair_QString_QVariant, QString, QStringList, QUrl, QVariant};
use kourier_app::attach::{self, FolderEvent, FolderJobs, ListedPath, Look};
use kourier_app::desktop::DesktopHandle;
use kourier_app::folders::{FolderError, FolderSummary, Packed};
use kourier_app::{AppHandle, LocationFiles, NotificationContent, Prefs};
use kourier_model::{ConversationId, MessageId, NetworkKind, RESEND_FIELD};
use kourier_viewmodel::files::composer::{
    Changed, ChatFiles, ComposerFiles, Facts, FilesWork, FolderFailure, FolderResult, FolderWarn,
    LocationStep, PackedFolder, QuestionChange, SendStep, pasted_name, skipped_notice,
};
use kourier_viewmodel::files::{
    FileFacts, FolderCount, ListedFile, LocationAnswer, LocationPref, LocationQuestion,
    LocationSend, PlanAnswer, StripRules,
};
use kourier_viewmodel::i18n::trc;
use kourier_viewmodel::source::{FinishedSend, RefusedSend};
use kourier_viewmodel::{Changes, LoginView, LoginViewKind, SourceError};

use crate::app::pinned;
use crate::bridge::qobject::{self, App, AttachmentListModel, ComposerController};
use crate::models;
use crate::shared::Shared;

/// Merges `changes` and applies them after the current invokable returned (re-entrancy rule,
/// §8.5).
pub(crate) fn defer(shared: &Shared, app: Option<&CxxQtThread<App>>, changes: Changes) {
    if !changes.any() {
        return;
    }
    shared.borrow_mut().pending.merge(changes);
    if let Some(app) = app
        && app.queue(|app| app.apply_pending()).is_err()
    {
        tracing::debug!("App destroyed before a refresh");
    }
}

/// The core's look of a forward at a combo index (the order of the `forward-look` pref).
pub(crate) fn look_of(index: i32) -> kourier_viewmodel::forward::ForwardLook {
    use kourier_app::ForwardLookPref as P;
    use kourier_viewmodel::forward::ForwardLook as L;
    match P::from_index(index) {
        P::Plain => L::Plain,
        P::Header => L::Header,
        P::Quoted => L::Quoted,
        P::Picture => L::Picture,
    }
}

/// The combo index of a look.
pub(crate) fn look_index(look: kourier_viewmodel::forward::ForwardLook) -> i32 {
    use kourier_viewmodel::forward::ForwardLook as L;
    match look {
        L::Plain => 0,
        L::Header => 1,
        L::Quoted => 2,
        L::Picture => 3,
    }
}

/// Rust side of `ComposerController`.
///
/// The strip of files waiting to be sent has no limit of Kourier's own (architecture §1.1
/// goal 2; `kourier_viewmodel::files`): any number of files of any kinds is added in one go.
/// Adding does no I/O on the Qt thread: sizes are read on a worker thread and what the
/// network makes of the selection comes from the core's preview, both later.
pub struct ComposerRust {
    pub(crate) reply_to_id: i64,
    pub(crate) reply_author: QString,
    pub(crate) reply_text: QString,
    pub(crate) reply_icon: QString,
    pub(crate) reply_thumb: QString,
    pub(crate) edit_id: i64,
    pub(crate) edit_caption: bool,
    pub(crate) edit_text: QString,
    pub(crate) error: QString,
    pub(crate) notice: QString,
    /// The list model of the strip (owned by `App`, like the controller itself).
    pub(crate) files: *mut AttachmentListModel,
    pub(crate) attachment_count: i32,
    pub(crate) sendable_count: i32,
    pub(crate) refused_count: i32,
    pub(crate) message_count: i32,
    pub(crate) planned: bool,
    pub(crate) summary: QString,
    pub(crate) hint: QString,
    pub(crate) preparing: i32,
    /// Of `preparing`, the files the core has copied already.
    pub(crate) preparing_done: i32,
    /// The question about the folders that wait in the open chat's list (a map of what the
    /// dialog says; empty while there is nothing to ask).
    pub(crate) folder_question: QVariant,
    /// There is such a question.
    pub(crate) folder_asking: bool,
    /// The question Send asked about files that would leave with where they were taken (a
    /// map of what the dialog says, [`LocationQuestion`]; empty while there is none).
    pub(crate) location_question: QVariant,
    /// There is such a question: a Send meanwhile does nothing (critic F6).
    pub(crate) location_asking: bool,
    pub(crate) shared: Option<Shared>,
    pub(crate) app: Option<Box<CxxQtThread<App>>>,
    /// The running app (pasted files, the worker threads); `None` in pure UI tests.
    pub(crate) handle: Option<AppHandle>,
    /// The composer's file state below the seam: the open chat's strip, the strips parked for
    /// other chats, the pasted files that are out with the core, the two questions
    /// (`kourier_viewmodel::files::composer`).
    strips: ComposerFiles,
    /// The work on folders that is running off the Qt thread (counting, listing, packing).
    jobs: FolderJobs,
}

/// The strip's form of the setting "Files with location data".
pub(crate) fn location_pref(files: LocationFiles) -> LocationPref {
    match files {
        LocationFiles::Ask => LocationPref::Ask,
        LocationFiles::Always => LocationPref::Always,
        LocationFiles::Never => LocationPref::Never,
    }
}

impl Default for ComposerRust {
    fn default() -> Self {
        Self {
            reply_to_id: 0,
            reply_author: QString::default(),
            reply_text: QString::default(),
            reply_icon: QString::default(),
            reply_thumb: QString::default(),
            edit_id: 0,
            edit_caption: false,
            edit_text: QString::default(),
            error: QString::default(),
            notice: QString::default(),
            files: std::ptr::null_mut(),
            attachment_count: 0,
            sendable_count: 0,
            refused_count: 0,
            message_count: 0,
            planned: true,
            summary: QString::default(),
            hint: QString::default(),
            preparing: 0,
            preparing_done: 0,
            folder_question: QVariant::from(&QMap::<QMapPair_QString_QVariant>::default()),
            folder_asking: false,
            location_question: QVariant::from(&QMap::<QMapPair_QString_QVariant>::default()),
            location_asking: false,
            shared: None,
            app: None,
            handle: None,
            strips: ComposerFiles::new(),
            jobs: FolderJobs::new(),
        }
    }
}

/// Where a finished paste goes: the app (to write the file), the composer (to show it) and
/// the conversation that was open when the user pasted (its list gets the file, also when
/// another chat is open by the time the picture is encoded and written).
static PASTE: Mutex<Option<(AppHandle, CxxQtThread<ComposerController>, i64)>> = Mutex::new(None);

/// The local path of a `file://` URL or a plain absolute path.
pub(crate) fn local_path(url: &QString) -> Option<PathBuf> {
    let text = url.to_string();
    if text.starts_with('/') {
        return Some(PathBuf::from(text));
    }
    QUrl::from(url)
        .to_local_file()
        .map(|p| PathBuf::from(p.to_string()))
        .filter(|p| p.is_absolute())
}

/// Called on a worker thread with the clipboard image as PNG: writes it into the tmpfs paste
/// directory and adds it to the composer on the Qt thread. A panic stays here (cxx would abort
/// the app if it unwound into C++).
fn pasted(png: Vec<u8>) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| store_paste(png))).is_err() {
        tracing::error!("storing a pasted image panicked");
    }
}

fn store_paste(png: Vec<u8>) {
    let target = PASTE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let Some((handle, composer, conversation)) = target else {
        return;
    };
    if png.is_empty() {
        return;
    }
    let name = pasted_name();
    match handle.save_pasted(&name, &png) {
        Ok(path) => {
            let handle2 = handle.clone();
            let path2 = path.clone();
            if composer
                .queue(move |c| c.push_pasted(conversation, path))
                .is_err()
            {
                handle2.release_pasted(&path2);
            }
        }
        Err(e) => tracing::warn!(error = %e, "a pasted image could not be stored"),
    }
}

/// What a walk counted, as the list keeps it.
fn folder_count(summary: &FolderSummary) -> FolderCount {
    FolderCount {
        files: summary.files,
        bytes: summary.bytes,
        hidden: summary.skipped.hidden,
        links: summary.skipped.links,
        other: summary.skipped.special + summary.skipped.unreadable,
    }
}

/// A look at a file as the strip keeps it.
fn facts_of(look: Look) -> FileFacts {
    FileFacts {
        size: look.size,
        picture: look.picture,
        folder: look.folder,
    }
}

/// A listed file as the strip keeps it.
fn listed_of(file: ListedPath) -> ListedFile {
    ListedFile {
        path: file.path,
        size: file.size,
        picture: file.picture,
    }
}

/// Why folder work ended, as the machine tells it: a full disk is its own notice.
fn failure_of(error: FolderError) -> FolderFailure {
    match error {
        FolderError::Cancelled => FolderFailure::Cancelled,
        FolderError::Empty => FolderFailure::Empty,
        FolderError::Io(std::io::ErrorKind::StorageFull) => FolderFailure::Full,
        other => FolderFailure::Other(other.to_string()),
    }
}

/// What packing wrote, as the strip keeps it.
fn packed_of(packed: &Packed) -> PackedFolder {
    PackedFolder {
        bytes_out: packed.bytes_out,
        located: packed.located,
        missing: packed.missing,
    }
}

/// What a folder job's event tells the machine: the count so far, or the result.
enum FolderNews {
    Progress(u64, FolderCount),
    Done(u64, FolderResult),
}

fn news_of(event: FolderEvent) -> FolderNews {
    match event {
        FolderEvent::Progress(id, so_far) => FolderNews::Progress(id, folder_count(&so_far)),
        FolderEvent::Counted(id, result) => FolderNews::Done(
            id,
            FolderResult::Counted(result.map(|s| folder_count(&s)).map_err(failure_of)),
        ),
        FolderEvent::Listed(id, result) => FolderNews::Done(
            id,
            FolderResult::Listed(
                result
                    .map(|(files, summary)| {
                        (
                            files.into_iter().map(listed_of).collect(),
                            folder_count(&summary),
                        )
                    })
                    .map_err(failure_of),
            ),
        ),
        FolderEvent::Packed(id, path, result) => FolderNews::Done(
            id,
            FolderResult::Packed(path, result.map(|p| packed_of(&p)).map_err(failure_of)),
        ),
    }
}

impl ComposerRust {
    /// Split view: the strips of this composer count entry ids and serials from `origin` up
    /// (the second composer's range is disjoint from the first's).
    pub(crate) fn set_strip_origin(&mut self, origin: u64) {
        self.strips.set_origin(origin);
    }

    /// Split view: takes the files parked for `conversation` out (they follow the chat to the
    /// other pane's composer).
    pub(crate) fn take_parked(&mut self, conversation: i64) -> Option<ChatFiles> {
        self.strips.take_parked(ConversationId(conversation))
    }

    /// Split view: parks `files` for `conversation` (`set_conversation` then takes it as the
    /// open list).
    pub(crate) fn give_parked(&mut self, conversation: i64, files: ChatFiles) {
        self.strips.give_parked(ConversationId(conversation), files);
    }

    /// The setting "Files with location data" as it is now (Settings keep the one copy, F1);
    /// without a running app, "Ask each time".
    fn location_pref(&self) -> LocationPref {
        self.handle
            .as_ref()
            .map(|h| location_pref(h.desktop().prefs().location_files))
            .unwrap_or_default()
    }

    /// What the machine reads from the source and the settings before it shows the strip.
    fn facts(&self) -> Facts {
        let chat = self.strips.open_chat();
        let rule = self
            .shared
            .as_ref()
            .map(|s| s.borrow().source.archive_rule(chat))
            .unwrap_or_default();
        Facts {
            pref: self.location_pref(),
            rule,
        }
    }
}

impl qobject::ComposerController {
    /// The conversation the strip's files are for (the open one; `0`: none).
    pub(crate) fn conversation(&self) -> i64 {
        self.strips.open_chat().0
    }

    /// Shows the strip as it is: the list, the counts, the summary line.
    fn publish(mut self: Pin<&mut Self>) {
        let facts = self.facts();
        let published = self.as_mut().rust_mut().strips.publish(&facts);
        if let Some(model) = pinned(self.files) {
            models::set_rows(model, published.generation, published.rows);
        }
        let summary = published.summary;
        let int = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        // Every row of the list: files, and folders that are not files or an archive yet.
        let listed = int(summary.files + summary.folders);
        if *self.attachment_count() != listed {
            self.as_mut().set_attachment_count(listed);
        }
        let sendable = int(published.sendable);
        if *self.sendable_count() != sendable {
            self.as_mut().set_sendable_count(sendable);
        }
        if *self.refused_count() != int(summary.refused) {
            self.as_mut().set_refused_count(int(summary.refused));
        }
        let messages = int(summary.messages + summary.caption_messages);
        if *self.message_count() != messages {
            self.as_mut().set_message_count(messages);
        }
        if *self.planned() != published.planned {
            self.as_mut().set_planned(published.planned);
        }
        let text = QString::from(summary.text.as_str());
        if *self.summary() != text {
            self.as_mut().set_summary(text);
        }
        let hint = QString::from(summary.hint.as_str());
        if *self.hint() != hint {
            self.as_mut().set_hint(hint);
        }
        self.show_question(published.question);
    }

    /// The question about the folders that wait in the open list, as the dialog shows it
    /// (nothing while a folder is still being counted, or none waits).
    fn refresh_question(mut self: Pin<&mut Self>) {
        let rule = self.facts().rule;
        let change = self.as_mut().rust_mut().strips.question(rule);
        self.show_question(change);
    }

    /// Puts the folder question into the dialog's map, when it changed.
    fn show_question(mut self: Pin<&mut Self>, change: QuestionChange) {
        let (question, confirming) = match change {
            QuestionChange::Same => return,
            QuestionChange::Closed => (None, false),
            QuestionChange::Show {
                question,
                confirming,
            } => (Some(*question), confirming),
        };
        let mut map = QMap::<QMapPair_QString_QVariant>::default();
        if let Some(q) = &question {
            let mut text = |key: &str, value: &str| {
                map.insert(QString::from(key), QVariant::from(&QString::from(value)));
            };
            text("title", &q.title);
            text("text", &q.text);
            text("skipped", &q.skipped);
            text("addLabel", &q.add_label);
            text("addHint", &q.add_hint);
            text("zipLabel", &q.zip_label);
            text("zipHint", &q.zip_hint);
            text("confirm", &q.confirm);
            text("confirmLabel", &q.confirm_label);
            map.insert(QString::from("canZip"), QVariant::from(&q.can_zip));
            map.insert(QString::from("confirming"), QVariant::from(&confirming));
        }
        self.as_mut().set_folder_question(QVariant::from(&map));
        let asking = question.is_some();
        if *self.folder_asking() != asking {
            self.as_mut().set_folder_asking(asking);
        }
    }

    /// Does what the machine says: shows the strip and the notices again and runs its work.
    /// (A quote that came back is the caller's: `restore_refused`.)
    fn apply(mut self: Pin<&mut Self>, changed: Changed) {
        let Changed {
            work,
            publish,
            question,
            location_closed,
            notice,
            error,
            warnings,
            ..
        } = changed;
        for warning in warnings {
            match warning {
                FolderWarn::Pack(error) => {
                    tracing::warn!(error = %error, "a folder could not be packed");
                }
                FolderWarn::Read(error) => {
                    tracing::warn!(error = %error, "a folder could not be read");
                }
            }
        }
        if location_closed {
            self.as_mut().show_location(None);
        }
        if publish {
            self.as_mut().publish();
        } else if question {
            self.as_mut().refresh_question();
        }
        for item in work {
            self.as_mut().run_work(item);
        }
        if let Some(error) = error {
            self.as_mut().set_error(QString::from(error.as_str()));
        }
        if let Some(notice) = notice {
            self.as_mut().set_notice(QString::from(notice.as_str()));
        }
    }

    /// What a folder job reports, to the composer on the Qt thread (`false`: it is gone).
    fn reporter(&self) -> impl Fn(FolderEvent) -> bool + Send + Clone + 'static {
        let composer = self.qt_thread();
        move |event| match news_of(event) {
            FolderNews::Progress(id, so_far) => composer
                .queue(move |c| c.folder_progress(id, so_far))
                .is_ok(),
            FolderNews::Done(id, done) => composer.queue(move |c| c.folder_done(id, done)).is_ok(),
        }
    }

    /// One item of the machine's work. The jobs run only with a running app.
    fn run_work(mut self: Pin<&mut Self>, work: FilesWork) {
        match work {
            FilesWork::Plan(conversation, request) => {
                if let Some(shared) = self.shared.clone() {
                    shared.borrow_mut().source.plan_files(conversation, request);
                }
            }
            FilesWork::Release(paths) => {
                if let Some(handle) = &self.handle {
                    for path in &paths {
                        handle.release_pasted(path);
                    }
                }
            }
            FilesWork::Stop(ids) => self.as_mut().rust_mut().jobs.stop(&ids),
            FilesWork::Look(files) => {
                let Some(handle) = self.handle.clone() else {
                    return;
                };
                let composer = self.qt_thread();
                handle.runtime().spawn_blocking(move || {
                    let facts: Vec<(u64, FileFacts)> = files
                        .into_iter()
                        .map(|(id, path)| (id, facts_of(attach::look(&path))))
                        .collect();
                    if composer.queue(move |c| c.facts_ready(&facts)).is_err() {
                        tracing::debug!("the composer went before its files were looked at");
                    }
                });
            }
            FilesWork::Count { id, path } => {
                let Some(handle) = self.handle.clone() else {
                    return;
                };
                let report = self.reporter();
                self.as_mut()
                    .rust_mut()
                    .jobs
                    .count(&handle, id, path, report);
            }
            FilesWork::List(job) => {
                let Some(handle) = self.handle.clone() else {
                    return;
                };
                let report = self.reporter();
                self.as_mut()
                    .rust_mut()
                    .jobs
                    .list(&handle, job.id, job.path, report);
            }
            FilesWork::Pack(jobs) => {
                let Some(handle) = self.handle.clone() else {
                    return;
                };
                let report = self.reporter();
                let jobs = jobs.into_iter().map(|j| (j.id, j.path, j.name)).collect();
                self.as_mut().rust_mut().jobs.pack(&handle, jobs, report);
            }
        }
    }

    /// The answer to the question about the folders: `add` (the files inside join the
    /// list; when they are very many, this asks once more and the next `add` does it),
    /// `zip` (each folder is packed into one archive), `back` (from the second question to
    /// the first) or `cancel` (the folders leave the list).
    pub fn answer_folders(mut self: Pin<&mut Self>, answer: &QString) {
        let changed = self
            .as_mut()
            .rust_mut()
            .strips
            .answer_folders(&answer.to_string());
        self.apply(changed);
    }

    /// Fixture pages only (`App.fixtureFolders`): `add` answers the question as the user
    /// would; `zip` packs the first folder for real and leaves the others standing part
    /// way, without a worker, so a picture of packing does not depend on the disk.
    pub(crate) fn fixture_folders(mut self: Pin<&mut Self>, answer: &str) -> bool {
        if self.strips.asked().is_none() {
            return false;
        }
        if answer != "zip" {
            self.answer_folders(&QString::from(answer));
            return true;
        }
        let mut jobs = self
            .as_mut()
            .rust_mut()
            .strips
            .strip_mut()
            .answer_zip()
            .into_iter();
        let Some(first) = jobs.next() else {
            return false;
        };
        for job in jobs {
            let bytes = self
                .strips
                .strip()
                .files()
                .iter()
                .find(|f| f.id == job.id)
                .and_then(|f| f.folder)
                .map_or(0, |f| f.count.bytes);
            let part = u64::try_from((u128::from(bytes) * 45).div_ceil(100)).unwrap_or(bytes);
            self.as_mut()
                .rust_mut()
                .strips
                .strip_mut()
                .folder_packing(job.id, part);
        }
        self.as_mut().run_work(FilesWork::Pack(vec![first]));
        self.publish();
        true
    }

    /// How far the work on folder `id` is: its count so far, or the bytes packed.
    fn folder_progress(mut self: Pin<&mut Self>, id: u64, so_far: FolderCount) {
        let changed = self.as_mut().rust_mut().strips.folder_progress(id, so_far);
        self.apply(changed);
    }

    /// The work on folder `id` ended.
    fn folder_done(mut self: Pin<&mut Self>, id: u64, done: FolderResult) {
        self.as_mut().rust_mut().jobs.done(id);
        let changed = self.as_mut().rust_mut().strips.folder_done(id, done);
        self.apply(changed);
    }

    /// Asks the core how the files would be sent, unless its answer for this selection is in.
    pub(crate) fn replan(mut self: Pin<&mut Self>) {
        let changed = self.as_mut().rust_mut().strips.replan();
        self.apply(changed);
    }

    /// What a worker thread found about the files arrived. A file without a size
    /// (unreadable, a socket) is not looked at again: the core's plan says what is wrong
    /// with it. A folder among them becomes a folder entry, is left out of the plan and is
    /// counted now.
    pub(crate) fn facts_ready(mut self: Pin<&mut Self>, facts: &[(u64, FileFacts)]) {
        let changed = self.as_mut().rust_mut().strips.facts_ready(facts);
        self.apply(changed);
    }

    /// The core's answer to a plan request arrived.
    pub(crate) fn plan_ready(mut self: Pin<&mut Self>, answer: &PlanAnswer) {
        let changed = self.as_mut().rust_mut().strips.plan_ready(answer);
        self.apply(changed);
    }

    /// The core could not answer the plan request with this serial.
    pub(crate) fn plan_failed(mut self: Pin<&mut Self>, serial: u64) {
        let changed = self.as_mut().rust_mut().strips.plan_failed(serial);
        self.apply(changed);
    }

    /// The conversation the composer writes to changed. The files waiting for the chat that
    /// is left stay with it, and the ones that waited for the new chat are there again.
    pub(crate) fn set_conversation(mut self: Pin<&mut Self>, conversation: i64) {
        let chat = ConversationId(conversation);
        if self.strips.open_chat() == chat {
            self.refresh_preparing();
            return;
        }
        // What the new chat's network says about files (without a source the strip keeps its own).
        let rules = self
            .shared
            .as_ref()
            .map(|s| s.borrow().source.strip_rules(chat));
        let changed = self.as_mut().rust_mut().strips.switch(chat, rules);
        self.as_mut().apply(changed);
        self.refresh_preparing();
    }

    /// `from` was merged into `into` (§3.3), whether or not either is the open chat: the
    /// files that waited for `from` go on waiting for `into`, and when both had files
    /// waiting, the two lists become one.
    pub(crate) fn merge_conversations(mut self: Pin<&mut Self>, from: i64, into: i64) {
        let changed = self
            .as_mut()
            .rust_mut()
            .strips
            .merge(ConversationId(from), ConversationId(into));
        self.apply(changed);
    }

    /// `conversation` is gone for good (the user deleted the chat): the files that waited
    /// for it are dropped.
    pub(crate) fn forget_conversation(mut self: Pin<&mut Self>, conversation: i64) {
        let changed = self
            .as_mut()
            .rust_mut()
            .strips
            .forget(ConversationId(conversation));
        self.apply(changed);
    }

    /// How many chats that are not open have files waiting in their composer.
    pub fn parked_chats(&self) -> usize {
        self.strips.parked_chats()
    }

    /// What the open conversation's network says about files (types some client will not
    /// save): the list passes it on beside the files it is about.
    pub(crate) fn refresh_rules(mut self: Pin<&mut Self>) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let rules: StripRules = shared.borrow().source.strip_rules(self.strips.open_chat());
        let changed = self.as_mut().rust_mut().strips.set_rules(rules);
        self.apply(changed);
    }

    /// How many files the core is still preparing for the open conversation, and how many of
    /// them it has copied.
    pub(crate) fn refresh_preparing(mut self: Pin<&mut Self>) {
        let conversation = ConversationId(self.conversation());
        let (count, done) = self.shared.as_ref().map_or((0, 0), |s| {
            let state = s.borrow();
            (
                state.source.preparing_files(conversation),
                state.source.prepared_files(conversation),
            )
        });
        let count = i32::try_from(count).unwrap_or(i32::MAX);
        let done = i32::try_from(done).unwrap_or(i32::MAX).min(count);
        if *self.preparing_done() != done {
            self.as_mut().set_preparing_done(done);
        }
        if *self.preparing() != count {
            self.as_mut().set_preparing(count);
        }
    }

    /// Sends of files ended: the pasted files made for them are deleted once the core has
    /// its own copies (or will never take them).
    pub(crate) fn sends_finished(mut self: Pin<&mut Self>, finished: &[FinishedSend]) {
        let changed = self.as_mut().rust_mut().strips.sends_finished(finished);
        self.apply(changed);
    }

    /// Adds files to the strip of the open conversation.
    pub(crate) fn push_files(mut self: Pin<&mut Self>, paths: Vec<PathBuf>, pasted: bool) {
        let changed = self.as_mut().rust_mut().strips.add(paths, pasted);
        self.apply(changed);
    }

    /// A pasted picture was written for `conversation`, the chat that was open when the user
    /// pasted (pastes land here on the Qt thread). It joins that chat's list, also when the
    /// user has gone on to another chat meanwhile: it is there when that chat is opened.
    pub(crate) fn push_pasted(mut self: Pin<&mut Self>, conversation: i64, path: PathBuf) {
        let changed = self
            .as_mut()
            .rust_mut()
            .strips
            .add_pasted(ConversationId(conversation), path);
        self.apply(changed);
    }

    /// Adds `urls` to the strip in one go.
    pub fn add_files(mut self: Pin<&mut Self>, urls: &QStringList) -> i32 {
        let all = QList::<QString>::from(urls);
        let paths: Vec<PathBuf> = all.iter().filter_map(local_path).collect();
        let skipped = usize::try_from(all.len()).unwrap_or(0) - paths.len();
        let added = paths.len();
        self.as_mut().push_files(paths, false);
        if added > 0 {
            // Files in the composer are an edit of the message being written.
            self.pin_chat(self.conversation());
        }
        if skipped > 0 {
            // Not a refusal of a file: a link to something on the web is no file to send.
            self.as_mut()
                .set_notice(QString::from(skipped_notice(skipped).as_str()));
        } else if added > 0 && !self.notice().is_empty() {
            self.as_mut().set_notice(QString::default());
        }
        i32::try_from(added).unwrap_or(i32::MAX)
    }

    /// Adds one file to the strip.
    pub fn add_file(self: Pin<&mut Self>, url: &QString) -> bool {
        let mut list = QStringList::default();
        list.append(url.clone());
        self.add_files(&list) > 0
    }

    /// Removes entry `index` of the strip (a pasted file is deleted).
    pub fn remove_attachment(mut self: Pin<&mut Self>, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let changed = self.as_mut().rust_mut().strips.remove(index);
        self.apply(changed);
    }

    /// Empties the strip (pasted files are deleted).
    pub fn clear_attachments(mut self: Pin<&mut Self>) {
        let changed = self.as_mut().rust_mut().strips.clear();
        self.apply(changed);
    }

    /// Adds what the clipboard holds: files copied in a file manager, else an image (its PNG
    /// is encoded off the Qt thread). `false`: neither, the text area pastes text.
    pub fn paste(mut self: Pin<&mut Self>) -> bool {
        let files = qobject::clipboard_files();
        if !files.is_empty() {
            return self.add_files(&files) > 0;
        }
        let Some(handle) = self.handle.clone() else {
            return false;
        };
        *PASTE.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((handle, self.qt_thread(), self.conversation()));
        let started = qobject::paste_clipboard_image(pasted);
        if started {
            self.as_mut().set_notice(QString::default());
        }
        started
    }

    /// The text area holds a text or not (the caption of the files).
    pub fn set_has_text(mut self: Pin<&mut Self>, has_text: bool) {
        let changed = self.as_mut().rust_mut().strips.set_has_text(has_text);
        self.apply(changed);
    }

    /// What the text area holds (told when it rests). Only a caption longer than one message
    /// of the chat carries is kept: it goes first as several messages, and the plan counts
    /// them from its text.
    pub fn set_caption(mut self: Pin<&mut Self>, text: &QString) {
        let text = text.to_string();
        let conversation = self.strips.open_chat();
        let max = self
            .shared
            .as_ref()
            .and_then(|s| s.borrow().source.max_text_bytes(conversation))
            .and_then(|m| usize::try_from(m).ok());
        let changed = self.as_mut().rust_mut().strips.set_caption(&text, max);
        self.apply(changed);
    }

    /// Chooses how entry `index` of the strip is sent: as the file it is, or as what it holds.
    pub fn set_original(mut self: Pin<&mut Self>, index: i32, original: bool) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let changed = self.as_mut().rust_mut().strips.set_as_file(index, original);
        self.apply(changed);
    }

    /// Queues `send` (files of the open list with their caption) to `conversation`. The files
    /// the network cannot take, and those held for their location, stay in the strip.
    fn dispatch_files(
        mut self: Pin<&mut Self>,
        shared: &Shared,
        conversation: i64,
        send: LocationSend,
    ) -> bool {
        let LocationSend {
            paths,
            as_file,
            with_location,
            text,
        } = send;
        let reply = (*self.reply_to_id() > 0).then(|| MessageId(*self.reply_to_id()));
        let result = shared.borrow_mut().source.send_files(
            ConversationId(conversation),
            paths,
            as_file,
            with_location,
            &text,
            reply,
        );
        match result {
            Ok(request) => {
                // The quote went with the files (the machine replans itself).
                self.as_mut().clear_reply_banner();
                self.as_mut().rust_mut().strips.set_reply(0);
                let changed = self.as_mut().rust_mut().strips.sent(request);
                self.as_mut().apply(changed);
                self.as_mut().refresh_preparing();
                defer(
                    shared,
                    self.app.as_deref(),
                    Changes {
                        timeline: true,
                        conversations: true,
                        ..Changes::default()
                    },
                );
                true
            }
            Err(e) => {
                let changed = self.as_mut().rust_mut().strips.send_failed(&e);
                self.apply(changed);
                false
            }
        }
    }

    /// The setting "Files with location data" changed (Settings, the one owner): the list
    /// is shown again under it, its rows' notes and its counts.
    pub fn refresh_location_pref(self: Pin<&mut Self>) {
        self.publish();
    }

    /// Shows the location question (`None`: closes it).
    fn show_location(mut self: Pin<&mut Self>, question: Option<&LocationQuestion>) {
        if question.is_none() && !*self.location_asking() {
            return;
        }
        let mut map = QMap::<QMapPair_QString_QVariant>::default();
        if let Some(q) = question {
            let mut text = |key: &str, value: &str| {
                map.insert(QString::from(key), QVariant::from(&QString::from(value)));
            };
            text("title", &q.title);
            text("text", &q.text);
            text("more", &q.more);
            text("stillGoes", &q.still_goes);
            text("accessible", &q.accessible);
            text("sendLabel", &q.send_label);
            text("holdLabel", &q.hold_label);
            text("rememberLabel", &q.remember_label);
            text("settingsHint", &q.settings_hint);
            let mut names = QList::<QString>::default();
            for name in &q.names {
                names.append(QString::from(name.as_str()));
            }
            map.insert(
                QString::from("names"),
                QVariant::from(&QStringList::from(&names)),
            );
            map.insert(
                QString::from("focusDontSend"),
                QVariant::from(&q.focus_dont_send),
            );
            map.insert(
                QString::from("count"),
                QVariant::from(&i32::try_from(q.count).unwrap_or(i32::MAX)),
            );
        }
        self.as_mut().set_location_question(QVariant::from(&map));
        let asking = question.is_some();
        if *self.location_asking() != asking {
            self.as_mut().set_location_asking(asking);
        }
    }

    /// The answer to the location question: `send` (Send with Location) or `hold` (Don't
    /// Send). It applies to what the question was asked about: when that moved meanwhile,
    /// nothing goes and the question is asked again about what stands now. Returns whether
    /// the answer APPLIED: `false` when it was stale (or no question stood), so the dialog
    /// stores "Remember my choice" only for an answer that did something (U1). When files
    /// were sent, `sentFromQuestion` follows and clears the text area.
    pub fn answer_location(mut self: Pin<&mut Self>, answer: &QString) -> bool {
        let answer = match answer.to_string().as_str() {
            "send" => LocationAnswer::Send,
            "hold" => LocationAnswer::Hold,
            // The dialog was closed without an answer and Send is pressed again: the question
            // no longer stands. Nothing is sent, held or remembered; the next Send asks anew
            // about what stands then (with the text of that press).
            "dismiss" => {
                if self.as_mut().rust_mut().strips.dismiss_location() {
                    self.as_mut().show_location(None);
                }
                return false;
            }
            _ => return false,
        };
        // ("Remember my choice" is stored by the dialog through Settings, F1.)
        let (step, changed) = self.as_mut().rust_mut().strips.answer_location(answer);
        let conversation = self.conversation();
        self.as_mut().apply(changed);
        match step {
            LocationStep::NoQuestion => false,
            LocationStep::Stale(again) => {
                if let Some(question) = again {
                    self.show_location(Some(&question));
                }
                false
            }
            LocationStep::Nothing => true,
            LocationStep::Send(send) => {
                let Some(shared) = self.shared.clone() else {
                    return false;
                };
                if self.as_mut().dispatch_files(&shared, conversation, send) {
                    self.sent_from_question();
                }
                true
            }
        }
    }

    /// Sends `text` to `conversation` (or the strip's files with `text` as their caption);
    /// `true` when the source accepted it. Files that would leave with where they were taken
    /// go as the setting "Files with location data" says: asked about first (`false`, the
    /// question is open; `answerLocation` sends), always, or never (they stay in the list,
    /// and when no file would go, nothing goes and the text stays).
    pub fn send(mut self: Pin<&mut Self>, conversation: i64, text: &QString) -> bool {
        let Some(shared) = self.shared.clone() else {
            return false;
        };
        self.pin_chat(conversation);
        if *self.edit_id() > 0 {
            return self.send_edit(&shared, conversation, &text.to_string());
        }
        let body = text.to_string();
        // A staged forward goes first: the text is its comment (also an empty one).
        let staged = shared
            .borrow()
            .source
            .forward_of(ConversationId(conversation))
            .is_some_and(|s| !s.waiting);
        if staged {
            let sent = shared
                .borrow_mut()
                .source
                .send_staged_forward(ConversationId(conversation), &body);
            self.as_mut().forwards_changed();
            return sent;
        }
        let pref = self.location_pref();
        let step = self
            .as_mut()
            .rust_mut()
            .strips
            .send(ConversationId(conversation), &body, pref);
        match step {
            SendStep::Busy => false,
            SendStep::Wait => {
                // A verdict pending, or a quote the files cannot carry and no text for it:
                // the strip's hint says so.
                let hint = self.strips.hint();
                self.as_mut().set_notice(QString::from(hint.as_str()));
                false
            }
            SendStep::Ask(question) => {
                self.as_mut().publish();
                self.show_location(Some(&question));
                false
            }
            SendStep::Held => {
                self.as_mut().publish();
                let held = self.strips.held_notice();
                self.set_notice(QString::from(held.as_str()));
                false
            }
            SendStep::Files(send) => self.dispatch_files(&shared, conversation, send),
            SendStep::Text => self.send_text(&shared, conversation, &body),
        }
    }

    /// Stages a forward into `target`'s composer (the contract with the split-view line).
    pub fn stage_forward(
        mut self: Pin<&mut Self>,
        target: i64,
        source: i64,
        ids: &QStringList,
    ) -> bool {
        let Some(shared) = self.shared.clone() else {
            return false;
        };
        let ids: Vec<MessageId> = crate::app::ids_of(ids).into_iter().map(MessageId).collect();
        let staged = shared.borrow_mut().source.stage_forward(
            ConversationId(target),
            ConversationId(source),
            ids,
        );
        self.as_mut().forwards_changed();
        if staged {
            self.pin_chat(target);
        }
        staged
    }

    /// The staged forward of `conversation` as the card's map (empty when none stands).
    pub fn forward_of(&self, conversation: i64) -> QVariant {
        let staged = self
            .shared
            .as_ref()
            .and_then(|s| s.borrow().source.forward_of(ConversationId(conversation)));
        match staged {
            Some(s) => crate::models::timeline::map(vec![
                (
                    "count",
                    QVariant::from(&i32::try_from(s.count).unwrap_or(i32::MAX)),
                ),
                ("from", QVariant::from(&QString::from(s.from.as_str()))),
                ("look", QVariant::from(&look_index(s.look))),
                ("native", QVariant::from(&s.native)),
                ("waiting", QVariant::from(&s.waiting)),
            ]),
            None => crate::models::timeline::map(Vec::new()),
        }
    }

    /// The card's Look combo.
    pub fn set_forward_look(mut self: Pin<&mut Self>, conversation: i64, look: i32) -> bool {
        let Some(shared) = self.shared.clone() else {
            return false;
        };
        let done = shared
            .borrow_mut()
            .source
            .set_forward_look(ConversationId(conversation), look_of(look));
        self.as_mut().forwards_changed();
        done
    }

    /// The card's X: drops the staged forward (and cancels its job).
    pub fn drop_forward(mut self: Pin<&mut Self>, conversation: i64) -> bool {
        let Some(shared) = self.shared.clone() else {
            return false;
        };
        let done = shared
            .borrow_mut()
            .source
            .drop_forward(ConversationId(conversation));
        self.as_mut().forwards_changed();
        done
    }

    /// Sends `body` by itself.
    fn send_text(mut self: Pin<&mut Self>, shared: &Shared, conversation: i64, body: &str) -> bool {
        let reply = (*self.reply_to_id() > 0).then(|| MessageId(*self.reply_to_id()));
        let result =
            shared
                .borrow_mut()
                .source
                .send_text(ConversationId(conversation), body, reply);
        match result {
            Ok(_) => {
                self.as_mut().cancel_reply();
                self.as_mut().set_error(QString::default());
                self.as_mut().set_notice(QString::default());
                defer(
                    shared,
                    self.app.as_deref(),
                    Changes {
                        timeline: true,
                        conversations: true,
                        ..Changes::default()
                    },
                );
                true
            }
            Err(SourceError::Empty) => false,
            Err(e) => {
                self.as_mut()
                    .set_error(QString::from(e.to_string().as_str()));
                false
            }
        }
    }

    /// Replaces the text (or caption) of the message being edited with `text`.
    fn send_edit(mut self: Pin<&mut Self>, shared: &Shared, conversation: i64, text: &str) -> bool {
        let message = MessageId(*self.edit_id());
        let result =
            shared
                .borrow_mut()
                .source
                .edit_message(ConversationId(conversation), message, text);
        match result {
            // Sent, or nothing changed: either way the edit is over.
            Ok(_) => {
                self.as_mut().set_error(QString::default());
                self.as_mut().set_notice(QString::default());
                self.as_mut().leave_edit();
                defer(
                    shared,
                    self.app.as_deref(),
                    Changes {
                        timeline: true,
                        conversations: true,
                        ..Changes::default()
                    },
                );
                true
            }
            // A text cannot become empty: stay in edit mode.
            Err(SourceError::Empty) => false,
            // The window ended while the user typed: say so and keep their text.
            Err(SourceError::CannotSend(why)) => {
                self.as_mut().set_notice(QString::from(why.as_str()));
                false
            }
            Err(e) => {
                self.as_mut()
                    .set_error(QString::from(e.to_string().as_str()));
                false
            }
        }
    }

    /// Shows the reply banner for `message` of `conversation`.
    pub fn reply_to(mut self: Pin<&mut Self>, conversation: i64, message: i64) -> bool {
        let quote = self.shared.as_ref().and_then(|s| {
            s.borrow()
                .source
                .reply_target(ConversationId(conversation), MessageId(message))
        });
        let Some(quote) = quote else {
            return false;
        };
        self.pin_chat(conversation);
        // A reply and an edit exclude each other.
        self.as_mut().cancel_edit();
        self.as_mut()
            .set_reply_author(QString::from(quote.author.as_str()));
        self.as_mut()
            .set_reply_text(QString::from(quote.text.as_str()));
        self.as_mut()
            .set_reply_icon(QString::from(quote.icon.as_str()));
        self.as_mut()
            .set_reply_thumb(QString::from(quote.thumb_url.as_str()));
        self.as_mut().set_reply_to_id(message);
        self.as_mut().rust_mut().strips.set_reply(message);
        // Whether files can carry the quote is part of the plan.
        self.replan();
        true
    }

    /// Hides the reply banner.
    pub fn cancel_reply(mut self: Pin<&mut Self>) {
        if *self.reply_to_id() != 0 {
            self.as_mut().clear_reply_banner();
            self.as_mut().rust_mut().strips.set_reply(0);
            self.replan();
        }
    }

    /// The banner's properties back to none (the quote's plan is the caller's business).
    fn clear_reply_banner(mut self: Pin<&mut Self>) {
        self.as_mut().set_reply_to_id(0);
        self.as_mut().set_reply_author(QString::default());
        self.as_mut().set_reply_text(QString::default());
        self.as_mut().set_reply_icon(QString::default());
        self.as_mut().set_reply_thumb(QString::default());
    }

    /// Starts editing `message` of `conversation`.
    pub fn start_edit(mut self: Pin<&mut Self>, conversation: i64, message: i64) -> bool {
        let target = self.shared.as_ref().and_then(|s| {
            s.borrow()
                .source
                .edit_target(ConversationId(conversation), MessageId(message))
        });
        let Some(target) = target else {
            return false;
        };
        if *self.edit_id() == message {
            return true;
        }
        self.pin_chat(conversation);
        // Another edit in progress gives the text area back first.
        self.as_mut().cancel_edit();
        self.as_mut().cancel_reply();
        let text = QString::from(target.text.as_str());
        self.as_mut().set_edit_caption(target.caption);
        self.as_mut().set_edit_text(text.clone());
        self.as_mut().set_edit_id(message);
        self.edit_started(text);
        true
    }

    /// Starts editing the newest own message of `conversation` that can be edited.
    pub fn edit_last(self: Pin<&mut Self>, conversation: i64) -> bool {
        let last = self.shared.as_ref().and_then(|s| {
            s.borrow()
                .source
                .last_editable(ConversationId(conversation))
        });
        match last {
            Some(message) => self.start_edit(conversation, message.0),
            None => false,
        }
    }

    fn leave_edit(mut self: Pin<&mut Self>) {
        if *self.edit_id() == 0 {
            return;
        }
        self.as_mut().set_edit_id(0);
        self.as_mut().set_edit_caption(false);
        self.as_mut().set_edit_text(QString::default());
        self.edit_finished();
    }

    /// Leaves edit mode without changing the message.
    pub fn cancel_edit(self: Pin<&mut Self>) {
        self.leave_edit();
    }

    /// Files of a `SendFiles` the core did not take. The ones it named come back marked with
    /// their reasons (the others went out without them). A request refused as a whole comes
    /// back with its quote, unless the user is already composing something else in that chat
    /// (its caption returned as the draft). Files for a chat that is not open go back into
    /// that chat's list: they are there, with their reasons, when the user opens it.
    pub(crate) fn restore_refused(mut self: Pin<&mut Self>, refused: RefusedSend, open: i64) {
        let editing = *self.edit_id() != 0;
        let handle = self.handle.clone();
        let is_pasted = |path: &PathBuf| handle.as_ref().is_some_and(|h| h.is_pasted(path));
        let mut changed = self.as_mut().rust_mut().strips.restore_refused(
            refused,
            ConversationId(open),
            editing,
            is_pasted,
        );
        let reply = changed.reply.take();
        self.as_mut().apply(changed);
        if let Some(reply) = reply
            && *self.reply_to_id() == 0
        {
            self.reply_to(open, reply.0);
        }
    }

    /// The user edited this chat's composer: its preview tab, if it is one, becomes a normal tab.
    fn pin_chat(&self, conversation: i64) {
        if conversation != 0
            && let Some(app) = self.app.as_deref()
        {
            let _ = app.queue(move |app| app.pin_chat(conversation));
        }
    }

    /// Stores the text of a conversation the composer leaves.
    pub fn save_draft(self: Pin<&mut Self>, conversation: i64, text: &QString) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        if conversation == 0 {
            return;
        }
        shared
            .borrow_mut()
            .source
            .save_draft(ConversationId(conversation), &text.to_string());
        defer(
            &shared,
            self.app.as_deref(),
            Changes {
                conversations: true,
                ..Changes::default()
            },
        );
    }

    /// The draft of `conversation`.
    pub fn draft(&self, conversation: i64) -> QString {
        self.shared.as_ref().map_or_else(QString::default, |s| {
            QString::from(
                s.borrow()
                    .source
                    .draft(ConversationId(conversation))
                    .as_str(),
            )
        })
    }

    /// The user is typing (`true`) or stopped (`false`) in `conversation`.
    pub fn set_typing(self: Pin<&mut Self>, conversation: i64, on: bool) {
        if on {
            // `setTyping(true)` comes only from the user's own typing (a restored draft does not send it).
            self.pin_chat(conversation);
        }
        if let Some(shared) = self.shared.clone()
            && conversation != 0
        {
            shared
                .borrow_mut()
                .source
                .set_typing(ConversationId(conversation), on);
        }
    }

    /// Hides the notice.
    pub fn clear_notice(mut self: Pin<&mut Self>) {
        if let Some(shared) = self.shared.clone() {
            shared.borrow_mut().source.clear_notice();
        }
        if !self.notice().is_empty() {
            self.as_mut().set_notice(QString::default());
        }
    }
}

/// Rust side of `LoginController`.
pub struct LoginRust {
    pub(crate) network: QString,
    pub(crate) kind: QString,
    pub(crate) title: QString,
    pub(crate) hint: QString,
    pub(crate) qr: QString,
    pub(crate) code: QString,
    pub(crate) progress: f64,
    pub(crate) error: QString,
    pub(crate) retry: bool,
    pub(crate) leave: QString,
    pub(crate) fields: QVariant,
    /// The emoji of the emoji step as a list of `{glyph, name}` maps (empty at every other
    /// step), and whether the QR code is replaced by a new one while the page waits (the
    /// page says so only then): both written by the viewmodel.
    pub(crate) emoji: QVariant,
    pub(crate) rotates: bool,
    /// The way that runs (`qr`, `pair-code`), the other way the page offers (empty: none) and
    /// its button's label, the numbered instructions, the line above input fields and the
    /// network's icon key: all written by the viewmodel, none by the backend.
    pub(crate) flow: QString,
    pub(crate) other_flow: QString,
    pub(crate) other_flow_label: QString,
    pub(crate) steps: QStringList,
    pub(crate) explain: QString,
    pub(crate) icon: QString,
    /// The label of the button that asks for a new login code (empty: the step offers none) and
    /// the wait that REMAINS before it may be used, in ms (0: at once): both written by the
    /// viewmodel from the code field's delivery, set BEFORE `kind` so the page reads them when
    /// the step turns up (the page restarts its timer at every `input` step).
    pub(crate) resend_label: QString,
    pub(crate) resend_after_ms: i32,
    pub(crate) shared: Option<Shared>,
    pub(crate) app: Option<Box<CxxQtThread<App>>>,
    /// Values typed into the current input step, by field id.
    values: Vec<(String, String)>,
    /// `(step id, txn)` of the shown step: new steps reset the typed values.
    step: (String, u64),
}

impl Default for LoginRust {
    fn default() -> Self {
        Self {
            network: QString::default(),
            kind: QString::from("waiting"),
            title: QString::default(),
            hint: QString::default(),
            qr: QString::default(),
            code: QString::default(),
            progress: -1.0,
            error: QString::default(),
            retry: false,
            leave: QString::default(),
            fields: QVariant::default(),
            emoji: QVariant::default(),
            rotates: false,
            flow: QString::default(),
            other_flow: QString::default(),
            other_flow_label: QString::default(),
            steps: QStringList::default(),
            explain: QString::default(),
            icon: QString::default(),
            resend_label: QString::default(),
            resend_after_ms: 0,
            shared: None,
            app: None,
            values: Vec::new(),
            step: (String::new(), 0),
        }
    }
}

fn fields_variant(v: &LoginView) -> QVariant {
    let mut list = QList::<QVariant>::default();
    for f in &v.fields {
        let mut m = QMap::<QMapPair_QString_QVariant>::default();
        let s = |t: &str| QVariant::from(&QString::from(t));
        m.insert(QString::from("id"), s(&f.id));
        m.insert(QString::from("label"), s(&f.label));
        m.insert(QString::from("kind"), s(&f.kind));
        m.insert(QString::from("value"), s(&f.value));
        m.insert(QString::from("required"), QVariant::from(&f.required));
        // The viewmodel's one line of plain text beside the field (a password's hint, an SMS
        // code's first word); empty: none.
        m.insert(QString::from("note"), s(&f.note));
        list.append(QVariant::from(&m));
    }
    QVariant::from(&list)
}

/// The emoji of a login step as the list QML reads: one `{glyph, name}` map each.
fn emoji_variant(v: &LoginView) -> QVariant {
    let mut list = QList::<QVariant>::default();
    for e in &v.emoji {
        let mut m = QMap::<QMapPair_QString_QVariant>::default();
        let s = |t: &str| QVariant::from(&QString::from(t));
        m.insert(QString::from("glyph"), s(&e.glyph));
        m.insert(QString::from("name"), s(&e.name));
        list.append(QVariant::from(&m));
    }
    QVariant::from(&list)
}

impl qobject::LoginController {
    /// Starts linking on `network`.
    pub fn start(mut self: Pin<&mut Self>, network: &QString) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let name = network.to_string();
        let view = match NetworkKind::from_str(&name) {
            Ok(kind) => shared.borrow_mut().source.start_login(kind),
            Err(_) => Err(SourceError::Unavailable),
        };
        self.as_mut().set_network(network.clone());
        match view {
            Ok(v) => self.show(&v),
            Err(e) => self.show(&LoginView {
                kind: LoginViewKind::Failed,
                title: trc("@title:window", "Linking Failed").into_owned(),
                error: match e {
                    SourceError::Unavailable => trc(
                        "@info:status",
                        "Linking is not available in this build yet.",
                    )
                    .into_owned(),
                    other => other.to_string(),
                },
                retry: true,
                progress: -1.0,
                ..LoginView::default()
            }),
        }
    }

    /// Switches to the other way of linking the same network: the page offered it with
    /// `other_flow`. The running login stops and the other starts at once; a refusal (no such
    /// flow, a step without the switch) changes nothing on the page.
    pub fn switch_flow(mut self: Pin<&mut Self>) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let flow = self.other_flow().to_string();
        if flow.is_empty() {
            return;
        }
        let view = shared.borrow_mut().source.switch_login_flow(&flow);
        if let Ok(v) = view {
            self.as_mut().show(&v);
        }
    }

    /// Sets the value of an input field of the current step.
    pub fn set_field(mut self: Pin<&mut Self>, id: &QString, value: &QString) {
        let (id, value) = (id.to_string(), value.to_string());
        let mut rust = self.as_mut().rust_mut();
        match rust.values.iter_mut().find(|(k, _)| *k == id) {
            Some(entry) => entry.1 = value,
            None => rust.values.push((id, value)),
        }
    }

    /// Answers the current input step with the field values.
    pub fn submit(self: Pin<&mut Self>) {
        let values = self.values.clone();
        self.answer(values);
    }

    /// Asks the network for a new login code: the request alone ([`RESEND_FIELD`]), never with the
    /// typed fields (a half-typed code stays on the page's field and is not sent). The step that
    /// follows (the same code step, now without the button when the network allows no more) is
    /// shown like any other.
    pub fn resend(self: Pin<&mut Self>) {
        self.answer(vec![(RESEND_FIELD.to_owned(), "1".to_owned())]);
    }

    /// Hands `values` to the core as the answer to the current step.
    fn answer(mut self: Pin<&mut Self>, values: Vec<(String, String)>) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let result = shared.borrow_mut().source.submit_login(values);
        match result {
            Ok(()) => {
                // Waiting for the next step.
                self.as_mut().set_kind(QString::from("waiting"));
            }
            Err(e) => {
                self.as_mut()
                    .set_error(QString::from(e.to_string().as_str()));
            }
        }
    }

    /// Abandons the login.
    pub fn cancel(self: Pin<&mut Self>) {
        if let Some(shared) = self.shared.clone() {
            shared.borrow_mut().source.cancel_login();
            // The link page no longer shows a history transfer of the account: the banner
            // takes it over. A replace whose announced account this was ended: the accounts
            // are read so the choice of shown accounts lets its slot go at once.
            defer(
                &shared,
                self.app.as_deref(),
                Changes {
                    transfer: true,
                    accounts: true,
                    ..Changes::default()
                },
            );
        }
        self.show(&LoginView {
            progress: -1.0,
            ..LoginView::default()
        });
    }

    /// Shows a login step.
    pub fn show(mut self: Pin<&mut Self>, v: &LoginView) {
        let step = (v.step_id.clone(), v.txn);
        if self.step != step {
            let mut rust = self.as_mut().rust_mut();
            rust.step = step;
            rust.values = v
                .fields
                .iter()
                .map(|f| (f.id.clone(), f.value.clone()))
                .collect();
        }
        self.as_mut().set_title(QString::from(v.title.as_str()));
        self.as_mut().set_hint(QString::from(v.hint.as_str()));
        self.as_mut().set_qr(QString::from(v.qr.as_str()));
        self.as_mut().set_code(QString::from(v.code.as_str()));
        self.as_mut().set_progress(v.progress);
        self.as_mut().set_error(QString::from(v.error.as_str()));
        self.as_mut().set_retry(v.retry);
        self.as_mut().set_leave(QString::from(v.leave.as_str()));
        self.as_mut().set_fields(fields_variant(v));
        self.as_mut().set_emoji(emoji_variant(v));
        self.as_mut().set_rotates(v.rotates);
        self.as_mut().set_flow(QString::from(v.flow.as_str()));
        self.as_mut()
            .set_other_flow(QString::from(v.other_flow.as_str()));
        self.as_mut()
            .set_other_flow_label(QString::from(v.other_flow_label.as_str()));
        let mut steps = QStringList::default();
        for step in &v.steps {
            steps.append(QString::from(step.as_str()));
        }
        self.as_mut().set_steps(steps);
        self.as_mut().set_explain(QString::from(v.explain.as_str()));
        self.as_mut().set_icon(QString::from(v.icon.as_str()));
        self.as_mut()
            .set_resend_label(QString::from(v.resend.as_str()));
        self.as_mut()
            .set_resend_after_ms(i32::try_from(v.resend_after_ms).unwrap_or(i32::MAX));
        // `kind` last: QML switches on it and then reads the fields above.
        self.set_kind(QString::from(v.kind.as_str()));
    }
}

#[cfg(debug_assertions)]
impl qobject::LoginController {
    /// Development control (`fill_login`): sets field values of the current input step, by id
    /// or in field order, and shows them in the form.
    pub(crate) fn dev_fill(
        mut self: Pin<&mut Self>,
        values: &crate::dev::protocol::LoginValues,
    ) -> Result<(), String> {
        use crate::dev::protocol::LoginValues;
        let ids: Vec<String> = self.values.iter().map(|(id, _)| id.clone()).collect();
        let pairs: Vec<(String, String)> = match values {
            LoginValues::ById(pairs) => {
                if let Some((id, _)) = pairs.iter().find(|(id, _)| !ids.contains(id)) {
                    return Err(format!("the login step has no field {id:?}"));
                }
                pairs.clone()
            }
            LoginValues::InOrder(list) => {
                if list.len() > ids.len() {
                    return Err(format!(
                        "{} values for {} fields of the login step",
                        list.len(),
                        ids.len()
                    ));
                }
                ids.iter().cloned().zip(list.iter().cloned()).collect()
            }
        };
        for (id, value) in &pairs {
            self.as_mut()
                .set_field(&QString::from(id.as_str()), &QString::from(value.as_str()));
        }
        // Show the typed values: the form's text fields are built from `fields`.
        let view = self
            .shared
            .as_ref()
            .and_then(|s| s.borrow().source.login_view());
        if let Some(mut view) = view {
            for f in &mut view.fields {
                if let Some((_, v)) = self.values.iter().find(|(id, _)| *id == f.id) {
                    f.value.clone_from(v);
                }
            }
            self.as_mut().set_fields(fields_variant(&view));
        }
        Ok(())
    }
}

/// `names` as the list QML reads.
fn names_list(names: &[String]) -> QStringList {
    let mut list = QStringList::default();
    for n in names {
        list.append(QString::from(n.as_str()));
    }
    list
}

/// Rust side of `SettingsController`.
pub struct SettingsRust {
    pub(crate) tray: bool,
    pub(crate) autostart: bool,
    pub(crate) start_hidden: bool,
    pub(crate) compact: bool,
    /// "Show chats of several accounts together" (`blend-accounts`). The App's choice of
    /// shown accounts follows it; the hidden accounts themselves are the App's to save.
    pub(crate) blend_accounts: bool,
    /// The avatar corner slider, 0 (square) to 100 (circle).
    pub(crate) avatar_corners: i32,
    /// The message corner slider, 0 to 100 (30: the bubbles of old).
    pub(crate) message_corners: i32,
    /// "Move chats with a draft to the top".
    pub(crate) drafts_on_top: bool,
    /// "Show account tags in the chat list".
    pub(crate) show_account_tags: bool,
    pub(crate) tint_rows: bool,
    pub(crate) chat_wallpaper: bool,
    pub(crate) notification_content: i32,
    /// "Files with location data" as the combo's index (0 ask, 1 always send, 2 never send).
    pub(crate) location_files: i32,
    /// "Forward to another account as": the combo's index (0 plain, 1 header, 2 quoted, 3 picture).
    pub(crate) forward_look: i32,
    /// What happens to disappearing messages whose time has come while this computer's
    /// clock is unconfirmed: the core's name of the option (`hide`, `keep`, `erase`); empty
    /// until the core has said.
    pub(crate) expiry_policy: QString,
    /// Whether quiet notices count for the conversation list: the core's name of the choice
    /// (`hide`, `show`); empty until the core has said.
    pub(crate) quiet_notices: QString,
    pub(crate) video_download: QString,
    /// Still frames of videos can be made here (true until the core says otherwise).
    pub(crate) video_frames: bool,
    /// The experimental networks the person turned on (the preference; a change takes effect
    /// when Kourier starts again).
    pub(crate) networks_on: QStringList,
    /// `model-colour`: `#rrggbb`, empty = the accent colour.
    pub(crate) model_colour: QString,
    /// `model-box`: a row id of the viewmodel's printer table, empty = none.
    pub(crate) model_box: QString,
    /// `model-slicer`: a table id of `kourier_app::slicers`, empty = OrcaSlicer.
    pub(crate) model_slicer: QString,
    /// Where changes are saved and applied (none in pure UI tests).
    pub(crate) desktop: Option<DesktopHandle>,
    /// The core's own settings are read and changed through the source.
    pub(crate) shared: Option<Shared>,
    pub(crate) app: Option<Box<CxxQtThread<App>>>,
}

impl Default for SettingsRust {
    fn default() -> Self {
        Self::from_prefs(&Prefs::default(), None)
    }
}

impl SettingsRust {
    /// The controller state for `prefs`.
    pub(crate) fn from_prefs(prefs: &Prefs, desktop: Option<DesktopHandle>) -> Self {
        Self {
            tray: prefs.tray,
            autostart: prefs.autostart,
            start_hidden: prefs.start_hidden,
            compact: prefs.compact,
            blend_accounts: prefs.blend_accounts,
            avatar_corners: i32::from(prefs.avatar_corners),
            message_corners: i32::from(prefs.message_corners),
            drafts_on_top: prefs.drafts_on_top,
            show_account_tags: prefs.show_account_tags,
            tint_rows: prefs.tint_rows,
            chat_wallpaper: prefs.chat_wallpaper,
            notification_content: prefs.notification_content.index(),
            location_files: prefs.location_files.index(),
            forward_look: prefs.forward_look.index(),
            expiry_policy: QString::default(),
            quiet_notices: QString::default(),
            video_download: QString::default(),
            video_frames: true,
            networks_on: names_list(&prefs.networks_on),
            model_colour: QString::from(prefs.model_colour.as_str()),
            // A row id the table no longer has reads as none.
            model_box: QString::from(
                kourier_viewmodel::printer_boxes::find(&prefs.model_box)
                    .map(|b| b.id())
                    .unwrap_or_default()
                    .as_str(),
            ),
            model_slicer: QString::from(prefs.model_slicer.as_str()),
            desktop,
            shared: None,
            app: None,
        }
    }

    /// The preferences this page holds, on top of the stored ones: what the page has no
    /// control for (the experimental networks that are turned on, the one-shot link request,
    /// the accounts the list hides, which the App writes) stays as the file has it. A field
    /// listed here is this page's alone: another writer's change of it would be undone by the
    /// next toggle.
    fn prefs(&self) -> Prefs {
        Prefs {
            tray: self.tray,
            autostart: self.autostart,
            start_hidden: self.start_hidden,
            compact: self.compact,
            blend_accounts: self.blend_accounts,
            avatar_corners: u8::try_from(self.avatar_corners.clamp(0, 100)).unwrap_or(100),
            message_corners: u8::try_from(self.message_corners.clamp(0, 100)).unwrap_or(30),
            drafts_on_top: self.drafts_on_top,
            show_account_tags: self.show_account_tags,
            tint_rows: self.tint_rows,
            chat_wallpaper: self.chat_wallpaper,
            notification_content: NotificationContent::from_index(self.notification_content),
            location_files: LocationFiles::from_index(self.location_files),
            forward_look: kourier_app::ForwardLookPref::from_index(self.forward_look),
            model_colour: self.model_colour.to_string(),
            model_box: self.model_box.to_string(),
            model_slicer: self.model_slicer.to_string(),
            ..self
                .desktop
                .as_ref()
                .map(DesktopHandle::prefs)
                .unwrap_or_default()
        }
    }
}

impl qobject::SettingsController {
    /// Stores the change, tells QML and hands the preferences to the desktop integration.
    fn update(mut self: Pin<&mut Self>, f: impl FnOnce(&mut SettingsRust) -> bool) {
        if !f(&mut self.as_mut().rust_mut()) {
            return;
        }
        if let Some(desktop) = &self.desktop {
            desktop.set_prefs(self.prefs());
        }
        self.changed();
    }

    /// `tray`.
    pub fn set_tray_pref(self: Pin<&mut Self>, value: bool) {
        self.update(|s| std::mem::replace(&mut s.tray, value) != value);
    }

    /// `autostart`.
    pub fn set_autostart_pref(self: Pin<&mut Self>, value: bool) {
        self.update(|s| std::mem::replace(&mut s.autostart, value) != value);
    }

    /// `startHidden`.
    pub fn set_start_hidden_pref(self: Pin<&mut Self>, value: bool) {
        self.update(|s| std::mem::replace(&mut s.start_hidden, value) != value);
    }

    /// `compact`.
    pub fn set_compact_pref(self: Pin<&mut Self>, value: bool) {
        self.update(|s| std::mem::replace(&mut s.compact, value) != value);
    }

    /// `blendAccounts`: saved, then the App's choice of shown accounts follows it (after the
    /// current call returned: the re-entrancy rule).
    pub fn set_blend_accounts_pref(mut self: Pin<&mut Self>, value: bool) {
        if self.blend_accounts == value {
            return;
        }
        self.as_mut().update(|s| {
            s.blend_accounts = value;
            true
        });
        if let Some(app) = self.app.as_deref()
            && app
                .queue(move |app| app.blend_setting_changed(value))
                .is_err()
        {
            tracing::debug!("App destroyed before the blend setting was applied");
        }
    }

    /// `setNetworkOn`: the preference of an experimental network. The change is saved at once
    /// and read back from the stored file's state, so another change that happens at the same
    /// time is not undone.
    pub fn set_network_on(mut self: Pin<&mut Self>, kind: &QString, on: bool) {
        let kind = kind.to_string();
        let Some(kind) = kourier_model::NetworkKind::ALL
            .into_iter()
            .find(|k| k.as_str() == kind)
        else {
            return;
        };
        let Some(desktop) = self.desktop.clone() else {
            return;
        };
        desktop.update_prefs(|p| p.set_network_on(kind, on));
        let list = names_list(&desktop.prefs().networks_on);
        if self.networks_on == list {
            return;
        }
        self.as_mut().rust_mut().networks_on = list;
        self.changed();
    }

    /// `accountsOf`: how many accounts of the network `kind` exist now.
    pub fn accounts_of(&self, kind: &QString) -> i32 {
        let kind = kind.to_string();
        let Some(shared) = &self.shared else {
            return 0;
        };
        let count = shared
            .borrow()
            .source
            .accounts()
            .iter()
            .filter(|a| a.network.as_str() == kind)
            .count();
        i32::try_from(count).unwrap_or(i32::MAX)
    }

    /// `avatarCorners` (0 to 100). Notification avatars read it from the preferences at each use.
    pub fn set_avatar_corners_pref(self: Pin<&mut Self>, value: i32) {
        let value = value.clamp(0, 100);
        self.update(|s| std::mem::replace(&mut s.avatar_corners, value) != value);
    }

    /// `messageCorners` (0 to 100).
    pub fn set_message_corners_pref(self: Pin<&mut Self>, value: i32) {
        let value = value.clamp(0, 100);
        self.update(|s| std::mem::replace(&mut s.message_corners, value) != value);
    }

    /// `draftsOnTop`: saved, then the App tells the list (after the current call returned).
    pub fn set_drafts_on_top_pref(mut self: Pin<&mut Self>, value: bool) {
        self.as_mut()
            .update(|s| std::mem::replace(&mut s.drafts_on_top, value) != value);
        self.list_look_follows();
    }

    /// `showAccountTags`: saved, then the App tells the list.
    pub fn set_show_account_tags_pref(mut self: Pin<&mut Self>, value: bool) {
        self.as_mut()
            .update(|s| std::mem::replace(&mut s.show_account_tags, value) != value);
        self.list_look_follows();
    }

    /// Queues the App's re-read of the list's look (the re-entrancy rule: not inside this call).
    fn list_look_follows(self: Pin<&mut Self>) {
        if let Some(app) = self.app.as_deref()
            && app.queue(|app| app.list_look_changed()).is_err()
        {
            tracing::debug!("App destroyed before the list look was applied");
        }
    }

    /// `tintRows`.
    pub fn set_tint_rows_pref(self: Pin<&mut Self>, value: bool) {
        self.update(|s| std::mem::replace(&mut s.tint_rows, value) != value);
    }

    /// `chatWallpaper`.
    pub fn set_chat_wallpaper_pref(self: Pin<&mut Self>, value: bool) {
        self.update(|s| std::mem::replace(&mut s.chat_wallpaper, value) != value);
    }

    /// `modelColour`: `#rrggbb` (kept lower case) or empty for the accent; anything else is
    /// refused. Written here and nowhere else: the viewer's button goes through this property.
    pub fn set_model_colour_pref(self: Pin<&mut Self>, value: &QString) {
        let text = value.to_string().to_ascii_lowercase();
        if !text.is_empty() && !kourier_app::prefs::is_tint(&text) {
            return;
        }
        let value = QString::from(text.as_str());
        self.update(|s| std::mem::replace(&mut s.model_colour, value.clone()) != value);
    }

    /// `modelBox`: a row id of the table, or empty for none; an unknown id is refused.
    pub fn set_model_box_pref(self: Pin<&mut Self>, value: &QString) {
        let text = value.to_string();
        if !text.is_empty() && kourier_viewmodel::printer_boxes::find(&text).is_none() {
            return;
        }
        let value = QString::from(text.as_str());
        self.update(|s| std::mem::replace(&mut s.model_box, value.clone()) != value);
    }

    /// `modelSlicer`: a table id of the slicers, or empty for the default (OrcaSlicer); an unknown
    /// id is refused. Written from the viewer only after a start that happened; "Other
    /// Application…" is never written.
    pub fn set_model_slicer_pref(self: Pin<&mut Self>, value: &QString) {
        let text = value.to_string();
        if !text.is_empty() && kourier_app::slicers::find(&text).is_none() {
            return;
        }
        let value = QString::from(text.as_str());
        self.update(|s| std::mem::replace(&mut s.model_slicer, value.clone()) != value);
    }

    /// `modelBoxes`.
    pub fn model_boxes(&self) -> QString {
        let rows: Vec<serde_json::Value> = kourier_viewmodel::printer_boxes::PRINTER_BOXES
            .iter()
            .map(|b| {
                serde_json::json!({
                    "id": b.id(),
                    "label": b.label(),
                    "w": b.w,
                    "d": b.d,
                    "h": b.h,
                })
            })
            .collect();
        QString::from(serde_json::Value::Array(rows).to_string().as_str())
    }

    /// `notificationContent` (0 name and message, 1 name only, 2 nothing).
    pub fn set_notification_content_pref(self: Pin<&mut Self>, value: i32) {
        let value = NotificationContent::from_index(value).index();
        self.update(|s| std::mem::replace(&mut s.notification_content, value) != value);
    }

    /// `locationFiles` (0 ask each time, 1 always send, 2 never send; out of range = ask).
    pub fn set_location_files_pref(self: Pin<&mut Self>, value: i32) {
        let value = LocationFiles::from_index(value).index();
        self.update(|s| std::mem::replace(&mut s.location_files, value) != value);
    }

    /// `forwardLook` (0 plain copy, 1 forwarded header, 2 header and quoted body, 3 as picture;
    /// out of range = header). The viewmodel's default follows at once.
    pub fn set_forward_look_pref(self: Pin<&mut Self>, value: i32) {
        let value = kourier_app::ForwardLookPref::from_index(value).index();
        if let Some(shared) = self.shared.clone() {
            shared
                .borrow_mut()
                .source
                .set_forward_default(look_of(value));
        }
        self.update(|s| std::mem::replace(&mut s.forward_look, value) != value);
    }

    /// The settings page is shown: what the core keeps is asked for (`expiryPolicy` follows
    /// when the answer is in). Nothing is read for the page before that.
    pub fn load(self: Pin<&mut Self>) {
        if let Some(shared) = self.shared.clone() {
            shared.borrow_mut().source.load_settings();
        }
    }

    /// `expiryPolicy`: chooses the option by the core's name for it. It holds at once and
    /// the core stores it; a name the core does not know changes nothing.
    pub fn set_expiry_policy_pref(mut self: Pin<&mut Self>, value: &QString) {
        if *value == self.expiry_policy {
            return;
        }
        let Some(shared) = self.shared.clone() else {
            return;
        };
        if !shared
            .borrow_mut()
            .source
            .set_expiry_policy(&value.to_string())
        {
            // Not taken: the page shows what holds.
            self.changed();
            return;
        }
        self.as_mut().rust_mut().expiry_policy = value.clone();
        self.as_mut().changed();
        // What the open chat and the list show follows the option.
        defer(
            &shared,
            self.app.as_deref(),
            Changes {
                timeline: true,
                conversations: true,
                ..Changes::default()
            },
        );
    }

    /// `quietNotices`: chooses by the core's name (`hide`, `show`). It holds at once and the
    /// core stores it; the list is read again behind the command (the source does that, and
    /// the new order comes with the answer). A name the core does not know changes nothing.
    pub fn set_quiet_notices_pref(mut self: Pin<&mut Self>, value: &QString) {
        if *value == self.quiet_notices {
            return;
        }
        let shown = match value.to_string().as_str() {
            "show" => true,
            "hide" => false,
            _ => {
                self.changed();
                return;
            }
        };
        let Some(shared) = self.shared.clone() else {
            return;
        };
        if !shared.borrow_mut().source.set_quiet_notices(shown) {
            // Not taken: the page shows what holds.
            self.changed();
            return;
        }
        self.as_mut().rust_mut().quiet_notices = value.clone();
        self.as_mut().changed();
    }

    /// `videoDownload`: `on` or `off`. It holds at once and the core stores it.
    pub fn set_video_download_pref(mut self: Pin<&mut Self>, value: &QString) {
        if *value == self.video_download {
            return;
        }
        let on = match value.to_string().as_str() {
            "on" => true,
            "off" => false,
            _ => {
                self.changed();
                return;
            }
        };
        let Some(shared) = self.shared.clone() else {
            return;
        };
        if !shared.borrow_mut().source.set_video_download(on) {
            self.changed();
            return;
        }
        self.as_mut().rust_mut().video_download = value.clone();
        self.as_mut().changed();
    }

    /// What the core says of videos (its answer, or its word after a change failed).
    pub(crate) fn show_video_download(
        mut self: Pin<&mut Self>,
        held: Option<kourier_viewmodel::VideoDownload>,
    ) {
        let name = QString::from(match held.map(|h| h.on) {
            None => "",
            Some(true) => "on",
            Some(false) => "off",
        });
        let frames = held.is_none_or(|h| h.frames);
        if self.video_download != name || self.video_frames != frames {
            self.as_mut().rust_mut().video_download = name;
            self.as_mut().rust_mut().video_frames = frames;
            self.changed();
        }
    }

    /// What the core says the choice is (its answer, or its word after a change failed).
    pub(crate) fn show_quiet_notices(mut self: Pin<&mut Self>, shown: Option<bool>) {
        let name = QString::from(match shown {
            None => "",
            Some(true) => "show",
            Some(false) => "hide",
        });
        if self.quiet_notices != name {
            self.as_mut().rust_mut().quiet_notices = name;
            self.changed();
        }
    }

    /// What the core says the option is (its answer, or its word after a change failed).
    pub(crate) fn show_expiry_policy(mut self: Pin<&mut Self>, name: Option<&'static str>) {
        let name = QString::from(name.unwrap_or_default());
        if self.expiry_policy != name {
            self.as_mut().rust_mut().expiry_policy = name;
            self.changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_reaches_the_strips_form() {
        assert_eq!(location_pref(LocationFiles::Ask), LocationPref::Ask);
        assert_eq!(location_pref(LocationFiles::Always), LocationPref::Always);
        assert_eq!(location_pref(LocationFiles::Never), LocationPref::Never);
        // Without a running app: Ask each time.
        assert_eq!(ComposerRust::default().location_pref(), LocationPref::Ask);
    }

    #[test]
    fn a_walk_is_counted_with_the_special_and_unreadable_as_other() {
        let summary = FolderSummary {
            files: 4,
            bytes: 900,
            skipped: kourier_app::folders::Skipped {
                hidden: 1,
                links: 2,
                special: 3,
                unreadable: 5,
            },
        };
        assert_eq!(
            folder_count(&summary),
            FolderCount {
                files: 4,
                bytes: 900,
                hidden: 1,
                links: 2,
                other: 8,
            }
        );
    }

    #[test]
    fn a_folder_error_becomes_the_failure_the_machine_tells_notices_by() {
        assert_eq!(failure_of(FolderError::Cancelled), FolderFailure::Cancelled);
        assert_eq!(failure_of(FolderError::Empty), FolderFailure::Empty);
        assert_eq!(
            failure_of(FolderError::Io(std::io::ErrorKind::StorageFull)),
            FolderFailure::Full
        );
        assert_eq!(
            failure_of(FolderError::Io(std::io::ErrorKind::PermissionDenied)),
            FolderFailure::Other(FolderError::Io(std::io::ErrorKind::PermissionDenied).to_string())
        );
        assert!(matches!(
            failure_of(FolderError::NotAFolder),
            FolderFailure::Other(_)
        ));
    }

    #[test]
    fn a_look_a_listed_file_and_an_archive_keep_every_field() {
        let facts = facts_of(Look {
            size: Some(7),
            picture: true,
            folder: false,
        });
        assert_eq!(
            facts,
            FileFacts {
                size: Some(7),
                picture: true,
                folder: false,
            }
        );
        let listed = listed_of(ListedPath {
            path: PathBuf::from("/t/a.png"),
            size: 9,
            picture: true,
        });
        assert_eq!(
            (listed.path, listed.size, listed.picture),
            (PathBuf::from("/t/a.png"), 9, true)
        );
        let packed = packed_of(&Packed {
            files: 3,
            bytes_in: 100,
            bytes_out: 40,
            skipped: kourier_app::folders::Skipped::default(),
            missing: 2,
            located: true,
        });
        assert_eq!(
            packed,
            PackedFolder {
                bytes_out: 40,
                located: true,
                missing: 2,
            }
        );
    }

    #[test]
    fn a_job_event_reaches_the_machine_in_its_own_form() {
        let summary = FolderSummary {
            files: 2,
            bytes: 10,
            ..FolderSummary::default()
        };
        let FolderNews::Progress(5, count) = news_of(FolderEvent::Progress(5, summary)) else {
            panic!("progress stays progress");
        };
        assert_eq!((count.files, count.bytes), (2, 10));
        let FolderNews::Done(6, FolderResult::Counted(Err(FolderFailure::Cancelled))) =
            news_of(FolderEvent::Counted(6, Err(FolderError::Cancelled)))
        else {
            panic!("a stopped count is a cancelled count");
        };
        let FolderNews::Done(7, FolderResult::Packed(path, Err(FolderFailure::Full))) =
            news_of(FolderEvent::Packed(
                7,
                PathBuf::from("/t/x.zip"),
                Err(FolderError::Io(std::io::ErrorKind::StorageFull)),
            ))
        else {
            panic!("a full disk stays one");
        };
        assert_eq!(path, PathBuf::from("/t/x.zip"));
    }
}
