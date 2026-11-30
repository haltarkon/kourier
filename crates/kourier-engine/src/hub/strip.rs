//! The composer's file strips on the wire (X4c1, design 2.2 to 2.8 and the lead's calls C1, C2,
//! C4, C6): one [`ComposerFiles`] per (client, chat), the work it asks for carried out here, the
//! plan answers and refusals of the chat's slot source routed back to the owning strips, and
//! `strip.changed` sent to the owner only.
//!
//! Row ids on the wire are the low 32 bits of the machine's entry ids (the high bits hold the
//! strip origin, far above what a JSON number holds exactly); a machine has one strip, so the
//! low bits identify a row.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;

use kourier_app::LocationFiles;
use kourier_app::attach::{self, FolderEvent, ListedPath};
use kourier_app::folders::{FolderError, FolderSummary, Packed};
use kourier_viewmodel::files::composer::{
    Changed, ComposerFiles, Facts, FilesWork, FolderFailure, FolderResult, FolderWarn,
    LocationStep, PackedFolder, QuestionChange, SendStep,
};
use kourier_viewmodel::source::{FinishedSend, RefusedSend};
use kourier_viewmodel::{
    FileFacts, FileRow, FolderCount, FolderQuestion, ListedFile, LocationAnswer, LocationPref,
    LocationQuestion, LocationSend, StripRules,
};

use super::*;

/// The low bits of an entry id that name a row on the wire.
const ID_MASK: u64 = 0xFFFF_FFFF;
/// Origins `k << 24` for k in 1..=255 (the arithmetic of Qt's composers).
const MAX_ORIGIN: u32 = 255;
/// The most uploads one client may hold open at once.
const MAX_OPEN_UPLOADS: usize = 8;
/// The most raw bytes one `strip.paste` call carries.
const PASTE_CHUNK: usize = 4 * 1024 * 1024;

/// What a worker thread or a folder job reports to a strip.
pub enum StripNews {
    /// Files looked at.
    Facts(Vec<(u64, FileFacts)>),
    /// A folder's count so far.
    Progress(u64, FolderCount),
    /// A folder job ended.
    Done(u64, FolderResult),
}

/// A finished archive that reached the hub after its strip was gone: released through
/// `release` (N2). Every other news of a gone strip is dropped.
fn release_orphan_archive(news: &StripNews, release: impl FnOnce(&Path)) {
    if let StripNews::Done(_, FolderResult::Packed(path, Ok(_))) = news {
        release(path);
    }
}

/// The network's rules told to every strip of `chat` (N3); what each machine says changed.
fn set_chat_rules(
    strips: &mut HashMap<Key, Machine>,
    chat: ConversationId,
    rules: &StripRules,
) -> Vec<(Key, Changed)> {
    strips
        .iter_mut()
        .filter(|(k, _)| k.1 == chat)
        .map(|(k, m)| (*k, m.files.set_rules(rules.clone())))
        .collect()
}

/// The free list of strip origins `k` (C1): the next free number after the last one taken,
/// round the ring, so a number given back is not used again until the others had their turn
/// (a late plan answer of a strip that is gone cannot meet a new strip of the same number).
#[derive(Default)]
pub(super) struct Origins {
    used: BTreeSet<u32>,
    last: u32,
    /// The most origins (255; fewer in a fixture test that reaches the end of the list).
    max: Option<u32>,
}

impl Origins {
    /// A list of at most `max` origins (test hook; fixture runs only).
    pub(super) fn with_max(max: u32) -> Self {
        Self {
            max: Some(max.clamp(1, MAX_ORIGIN)),
            ..Self::default()
        }
    }

    /// A free origin, `None` when all 255 are taken.
    pub(super) fn take(&mut self) -> Option<u32> {
        let max = self.max.unwrap_or(MAX_ORIGIN);
        let k = (self.last + 1..=max)
            .chain(1..=self.last.min(max))
            .find(|k| !self.used.contains(k))?;
        self.used.insert(k);
        self.last = k;
        Some(k)
    }

    /// Gives `k` back.
    pub(super) fn give(&mut self, k: u32) {
        self.used.remove(&k);
    }
}

// ---- Path checks (C4) ----

/// Every directory directly under the XDG data, config, state, cache and runtime dirs whose
/// name starts with `kourier` (any Kourier profile), and `KOURIER_HOME`, made absolute against
/// `cwd` the way `Paths::from_env` does (non-empty; a relative one is the working directory's).
pub(super) fn kourier_roots(env: &dyn Fn(&str) -> Option<OsString>, cwd: &Path) -> Vec<PathBuf> {
    let abs = |var: &str| env(var).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = abs("HOME");
    let mut bases = Vec::new();
    for (var, fallback) in [
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_STATE_HOME", ".local/state"),
        ("XDG_CACHE_HOME", ".cache"),
        ("XDG_RUNTIME_DIR", ""),
    ] {
        match abs(var) {
            Some(b) => bases.push(b),
            None if !fallback.is_empty() => {
                if let Some(h) = &home {
                    bases.push(h.join(fallback));
                }
            }
            None => {}
        }
    }
    let mut roots = Vec::new();
    let mut add = |p: PathBuf| {
        if let Ok(c) = p.canonicalize()
            && c != p
        {
            roots.push(c);
        }
        roots.push(p);
    };
    for base in bases {
        let Ok(entries) = std::fs::read_dir(&base) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            if name.to_string_lossy().starts_with("kourier") && e.path().is_dir() {
                add(e.path());
            }
        }
    }
    if let Some(h) = env("KOURIER_HOME").filter(|v| !v.is_empty()) {
        let h = PathBuf::from(h);
        add(if h.is_absolute() { h } else { cwd.join(h) });
    }
    roots
}

/// Trees that are the kernel's, not files: no strip takes a path below them (N5).
const NOT_FILES: [&str; 3] = ["/proc", "/sys", "/dev"];
/// The one place under `/dev` that holds ordinary files (a tmpfs): the CI's temporary
/// directory is there, and a person may keep a file there.
const SHM: &str = "/dev/shm";

/// The path as the strip may take it, or why not: absolute, no NUL, no `..`; neither it nor
/// its canonical form lies inside `roots`, and a folder holds none of them.
pub(super) fn check_path(path: &Path, roots: &[PathBuf]) -> Result<(), &'static str> {
    if path.as_os_str().is_empty() || path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err("not a usable path");
    }
    if !path.is_absolute() {
        return Err("the path is not absolute");
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("the path holds ..");
    }
    // Fail closed (N5): a path that cannot be resolved for any reason but "it is not there"
    // is judged by nothing, so it is not taken.
    let canon = match path.canonicalize() {
        Ok(c) => {
            // The canonical form is read from the links' text, the kernel opens what a magic
            // link points at: an unlinked file's `/proc/<pid>/fd/N` reads "<path> (deleted)",
            // and a decoy file of that name would stand in for it (r1). The kernel's file must
            // be the canonical one.
            use std::os::unix::fs::MetadataExt as _;
            let same = match (std::fs::metadata(path), std::fs::metadata(&c)) {
                (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
                _ => false,
            };
            if !same {
                return Err("the path does not resolve");
            }
            c
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A path that is there but does not resolve (a dangling link, a link to a magic
            // link of a pipe, a socket, a memfd or an unlinked file) is refused (I1); only a
            // path that does not exist at all stays, `look` fails on it later.
            if path.symlink_metadata().is_ok() {
                return Err("the path does not resolve");
            }
            path.to_path_buf()
        }
        Err(_) => return Err("the path cannot be resolved"),
    };
    // Nothing a person attaches lives in the kernel's views of itself.
    if [path, canon.as_path()]
        .iter()
        .any(|p| NOT_FILES.iter().any(|d| p.starts_with(d)) && !p.starts_with(SHM))
    {
        return Err("the path is not a file of the user's");
    }
    let folder = canon.is_dir();
    for r in roots {
        if path.starts_with(r) || canon.starts_with(r) {
            return Err("the path is inside a Kourier profile");
        }
        if folder && r.starts_with(&canon) {
            return Err("the folder holds a Kourier profile");
        }
    }
    Ok(())
}

/// The path checks as a value a worker thread can hold: nothing here touches the hub.
#[derive(Clone)]
pub(super) struct PathGuard {
    app: AppHandle,
    media_dir: PathBuf,
}

impl PathGuard {
    pub(super) fn new(app: AppHandle, media_dir: PathBuf) -> Self {
        Self { app, media_dir }
    }

    /// The checks of C4 for `paths`. Blocking (it follows links): never on the hub's thread.
    pub(super) fn check(&self, paths: &[PathBuf]) -> Result<(), RpcError> {
        let cwd = std::env::current_dir().unwrap_or_default();
        let mut roots = kourier_roots(&|v| std::env::var_os(v), &cwd);
        roots.push(self.media_dir.clone());
        // This profile's own directories, in whatever layout it runs (N6): raw and canonical.
        for d in self.app.profile_dirs() {
            if let Ok(c) = d.canonicalize()
                && c != *d
            {
                roots.push(c);
            }
            roots.push(d.clone());
        }
        for p in paths {
            check_path(p, &roots).map_err(|why| RpcError::new(rpc::code::INVALID_PARAMS, why))?;
            if self.app.is_profile_dir(p) {
                return Err(RpcError::new(
                    rpc::code::INVALID_PARAMS,
                    "the path is inside this profile",
                ));
            }
        }
        Ok(())
    }

    /// The folder a job may walk: checked again right before the walk, and the canonical
    /// path, so the walk starts where the check looked.
    pub(super) fn root(&self, path: &Path) -> Result<PathBuf, FolderError> {
        self.check(&[path.to_path_buf()])
            .map_err(|_| FolderError::Io(std::io::ErrorKind::PermissionDenied))?;
        path.canonicalize()
            .map_err(|e| FolderError::Unreadable(e.kind()))
    }
}

// ---- Conversions (as the Qt composer's) ----

fn folder_count(s: &FolderSummary) -> FolderCount {
    FolderCount {
        files: s.files,
        bytes: s.bytes,
        hidden: s.skipped.hidden,
        links: s.skipped.links,
        other: s.skipped.special + s.skipped.unreadable,
    }
}

fn facts_of(look: attach::Look) -> FileFacts {
    FileFacts {
        size: look.size,
        picture: look.picture,
        folder: look.folder,
    }
}

fn listed_of(f: ListedPath) -> ListedFile {
    ListedFile {
        path: f.path,
        size: f.size,
        picture: f.picture,
    }
}

fn failure_of(e: FolderError) -> FolderFailure {
    match e {
        FolderError::Cancelled => FolderFailure::Cancelled,
        FolderError::Empty => FolderFailure::Empty,
        FolderError::Io(std::io::ErrorKind::StorageFull) => FolderFailure::Full,
        other => FolderFailure::Other(other.to_string()),
    }
}

fn packed_of(p: &Packed) -> PackedFolder {
    PackedFolder {
        bytes_out: p.bytes_out,
        located: p.located,
        missing: p.missing,
    }
}

fn news_of(event: FolderEvent) -> StripNews {
    match event {
        FolderEvent::Progress(id, so_far) => StripNews::Progress(id, folder_count(&so_far)),
        FolderEvent::Counted(id, r) => StripNews::Done(
            id,
            FolderResult::Counted(r.map(|s| folder_count(&s)).map_err(failure_of)),
        ),
        FolderEvent::Listed(id, r) => StripNews::Done(
            id,
            FolderResult::Listed(
                r.map(|(files, s)| (files.into_iter().map(listed_of).collect(), folder_count(&s)))
                    .map_err(failure_of),
            ),
        ),
        FolderEvent::Packed(id, path, r) => StripNews::Done(
            id,
            FolderResult::Packed(path, r.map(|p| packed_of(&p)).map_err(failure_of)),
        ),
    }
}

fn row_dto(r: &FileRow) -> dto::StripRow {
    dto::StripRow {
        id: r.id & ID_MASK,
        name: r.name.clone(),
        kind: r.kind.to_owned(),
        picture: r.picture,
        size: r.size.clone(),
        reason: r.reason.clone(),
        part: r.part,
        part_first: r.part_first,
        part_last: r.part_last,
        part_through: r.part_through,
        can_original: r.can_original,
        as_file: r.original,
        note: r.note.clone(),
        stage: r.stage.to_owned(),
        progress: r.progress,
        located: r.located,
    }
}

fn u32_of(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn folder_question_dto(q: &FolderQuestion, confirming: bool) -> dto::StripFolderQuestion {
    dto::StripFolderQuestion {
        title: q.title.clone(),
        text: q.text.clone(),
        skipped: q.skipped.clone(),
        add_label: q.add_label.clone(),
        add_hint: q.add_hint.clone(),
        zip_label: q.zip_label.clone(),
        zip_hint: q.zip_hint.clone(),
        can_zip: q.can_zip,
        confirm: q.confirm.clone(),
        confirm_label: q.confirm_label.clone(),
        confirming,
    }
}

fn location_question_dto(q: &LocationQuestion) -> dto::StripLocationQuestion {
    dto::StripLocationQuestion {
        title: q.title.clone(),
        text: q.text.clone(),
        more: q.more.clone(),
        still_goes: q.still_goes.clone(),
        focus_dont_send: q.focus_dont_send,
        accessible: q.accessible.clone(),
        send_label: q.send_label.clone(),
        hold_label: q.hold_label.clone(),
        remember_label: q.remember_label.clone(),
        settings_hint: q.settings_hint.clone(),
        names: q.names.clone(),
        count: u32_of(q.count),
    }
}

// ---- One strip ----

struct View {
    rows: Vec<dto::StripRow>,
    summary: dto::StripSummary,
    counts: dto::StripCounts,
    hint: String,
}

/// One (client, chat) strip: the machine and what the wire shows of it.
pub(super) struct Machine {
    files: ComposerFiles,
    k: u32,
    reply: i64,
    /// The quote a refused send gave back, told to the client until it takes it up (N9).
    restored_reply: Option<i64>,
    folder_q: Option<(FolderQuestion, bool)>,
    location: Option<LocationQuestion>,
    notice: Option<String>,
    error: Option<String>,
    view: Option<View>,
    /// What the client was last told.
    sent: Option<dto::StripState>,
}

impl Machine {
    fn new(files: ComposerFiles, k: u32) -> Self {
        Self {
            files,
            k,
            reply: 0,
            restored_reply: None,
            folder_q: None,
            location: None,
            notice: None,
            error: None,
            view: None,
            sent: None,
        }
    }

    /// A send refused as a whole gave its quote `reply` back: told to the client until its next
    /// `strip.context`, `strip.send` or `strip.clear` (n2), and taken as the strip's quote when
    /// it has none. Then the plan is asked for again (n3): whether the files can carry the quote
    /// is part of it.
    fn restore_reply(&mut self, reply: i64) -> Option<Changed> {
        // A quote of the client's own stays, and nothing is given back over it (r3, as Qt's
        // composer restores only when it has no reply).
        if self.reply != 0 {
            return None;
        }
        self.restored_reply = Some(reply);
        self.reply = reply;
        self.files.set_reply(reply);
        Some(self.files.replan())
    }

    /// The quote a `strip.context` with the client's `reply` (0: none) leaves the strip with.
    /// The client states its quote, so a quote given back is not given again (n2); but a
    /// context without a quote that the client sent before it heard of the quote given back
    /// (handled in the same hub batch as the refusal) keeps that quote (r2).
    fn context_reply(&mut self, reply: i64) -> i64 {
        let told = self.sent.as_ref().and_then(|s| s.reply_to) == self.restored_reply;
        if reply == 0 && self.restored_reply.is_some() && !told {
            return self.reply;
        }
        self.restored_reply = None;
        reply
    }

    fn set_question(&mut self, change: QuestionChange) {
        match change {
            QuestionChange::Same => {}
            QuestionChange::Closed => self.folder_q = None,
            QuestionChange::Show {
                question,
                confirming,
            } => self.folder_q = Some((*question, confirming)),
        }
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.files
            .strip()
            .rows()
            .iter()
            .position(|r| r.id & ID_MASK == id)
    }

    fn state(&self, chat: ConversationId, preparing: (u32, u32)) -> Option<dto::StripState> {
        let v = self.view.as_ref()?;
        Some(dto::StripState {
            chat: chat.0,
            rows: v.rows.clone(),
            summary: v.summary.clone(),
            counts: v.counts,
            hint: v.hint.clone(),
            preparing: dto::StripPreparing {
                files: preparing.0,
                done: preparing.1,
            },
            folder_question: self
                .folder_q
                .as_ref()
                .map(|(q, c)| folder_question_dto(q, *c)),
            location_question: self.location.as_ref().map(location_question_dto),
            notice: self.notice.clone(),
            error: self.error.clone(),
            reply_to: self.restored_reply,
        })
    }
}

type Key = (u32, ConversationId);

fn location_files_of(pref: LocationPref) -> LocationFiles {
    match pref {
        LocationPref::Ask => LocationFiles::Ask,
        LocationPref::Always => LocationFiles::Always,
        LocationPref::Never => LocationFiles::Never,
    }
}

fn not_built() -> RpcError {
    RpcError::new(error::UNAVAILABLE, "not built yet")
}

impl Hub {
    fn location_pref(&self) -> LocationPref {
        match self.app.desktop().prefs().location_files {
            LocationFiles::Ask => LocationPref::Ask,
            LocationFiles::Always => LocationPref::Always,
            LocationFiles::Never => LocationPref::Never,
        }
    }

    /// `prefs.get` and `prefs.set`: the remembered choices. A change goes through the same
    /// door `strip.answerLocation`'s `remember` uses, only when the value differs, and every
    /// strip is published again: its rows (the reason a file stays, "Send asks again" or the
    /// setting's name), its sendable count and hint were computed under the old value and
    /// are cached in `Machine::view` until something republishes them.
    pub(super) fn prefs_call(&mut self, name: &str, p: Value) -> Answer {
        if name == method::PREFS_SET {
            let p: dto::PrefsSetParams = params(p)?;
            let choice = match p.location_files.as_deref() {
                None => None,
                Some(word) => Some(location_files_of(
                    LocationPref::from_word(word).ok_or_else(|| {
                        RpcError::new(rpc::code::INVALID_PARAMS, "unknown choice")
                    })?,
                )),
            };
            if let Some(choice) = choice {
                self.set_location_files(choice);
            }
        }
        ok(self.prefs_state())
    }

    /// Writes the choice when it differs, and tells the strips.
    fn set_location_files(&mut self, choice: LocationFiles) {
        let mut prefs = self.app.desktop().prefs();
        if prefs.location_files == choice {
            return;
        }
        prefs.location_files = choice;
        self.app.desktop().set_prefs(prefs);
        let keys: Vec<Key> = self.strips.keys().copied().collect();
        for key in keys {
            self.republish(key);
        }
    }

    fn prefs_state(&self) -> dto::PrefsState {
        let s = kourier_viewmodel::files::location_setting(self.location_pref());
        dto::PrefsState {
            location_files: dto::PrefChoice {
                title: s.title,
                value: s.value.word().to_owned(),
                choices: s
                    .choices
                    .into_iter()
                    .map(|c| dto::PrefOption {
                        id: c.pref.word().to_owned(),
                        label: c.label,
                        detail: c.detail,
                    })
                    .collect(),
            },
        }
    }

    fn slot_of(&self, chat: ConversationId) -> Option<&Slot> {
        self.by_chat
            .get(&chat)
            .and_then(|i| self.slots[*i].as_ref())
    }

    fn facts_for(&self, chat: ConversationId) -> Facts {
        let rule = self
            .slot_of(chat)
            .map(|s| s.source.archive_rule(chat))
            .unwrap_or_default();
        Facts {
            pref: self.location_pref(),
            rule,
        }
    }

    fn preparing_of(&self, chat: ConversationId) -> (u32, u32) {
        self.slot_of(chat).map_or((0, 0), |s| {
            let n = s.source.preparing_files(chat);
            let done = s.source.prepared_files(chat).min(n);
            (u32_of(n), u32_of(done))
        })
    }

    fn gone_flag(&self, conn: u32) -> Arc<AtomicBool> {
        self.conns
            .get(&conn)
            .map(|c| Arc::clone(&c.media.gone))
            .unwrap_or_default()
    }

    /// The path checks of C4 for these paths (at add and again at send). They run on the
    /// blocking pool before the request does (`on_request`): `paths_checked` says so.
    fn check_paths(&self, paths: &[PathBuf]) -> Result<(), RpcError> {
        if self.paths_checked {
            return Ok(());
        }
        self.guard.check(paths)
    }

    /// The paths a request must have checked before it runs: the ones `strip.add` names, and
    /// the files of the strip that a send or the answer of its question may hand to the core
    /// (a link can change in between).
    pub(super) fn paths_to_precheck(&self, conn: u32, name: &str, p: &Value) -> Vec<PathBuf> {
        match name {
            method::STRIP_ADD => serde_json::from_value::<dto::StripAddParams>(p.clone())
                .map(|p| p.paths.iter().map(PathBuf::from).collect())
                .unwrap_or_default(),
            method::STRIP_SEND | method::STRIP_ANSWER_LOCATION => {
                let Some(chat) = p.get("chat").and_then(Value::as_i64) else {
                    return Vec::new();
                };
                self.strips
                    .get(&(conn, ConversationId(chat)))
                    .map(|m| {
                        m.files
                            .strip()
                            .files()
                            .iter()
                            .filter(|f| !self.app.is_pasted(&f.path))
                            .map(|f| f.path.clone())
                            .collect()
                    })
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    /// A send whose paths failed the check shows why in its strip.
    pub(super) fn note_check_failed(&mut self, conn: u32, p: &Value, e: &RpcError) {
        let Some(chat) = p.get("chat").and_then(Value::as_i64) else {
            return;
        };
        if let Some(m) = self.strips.get_mut(&(conn, ConversationId(chat))) {
            m.error = Some(e.message.clone());
        }
    }

    /// The chat's network rules (types some client will not save) told again to every strip
    /// of the chat: its detail loads or changes after a strip may have been made (N3).
    pub(super) fn refresh_rules(&mut self, chat: ConversationId) {
        let Some(rules) = self.slot_of(chat).map(|s| s.source.strip_rules(chat)) else {
            return;
        };
        for (key, ch) in set_chat_rules(&mut self.strips, chat, &rules) {
            self.apply(key, ch);
        }
    }

    /// The strip of (`conn`, `chat`), made now when it does not exist.
    fn ensure_strip(&mut self, conn: u32, chat: ConversationId) -> Result<Key, RpcError> {
        self.require_open(conn, chat)?;
        let key = (conn, chat);
        if self.strips.contains_key(&key) {
            return Ok(key);
        }
        let Some(k) = self.origins.take() else {
            return Err(RpcError::new(error::BUSY, "too many open strips"));
        };
        let rules = self.slot_of(chat).map(|s| s.source.strip_rules(chat));
        let mut files = ComposerFiles::new();
        files.set_origin(u64::from(k) << 24);
        let changed = files.switch(chat, rules);
        files.strip_mut().set_markdown(true);
        self.strips.insert(key, Machine::new(files, k));
        self.apply(key, changed);
        self.republish(key);
        Ok(key)
    }

    fn republish(&mut self, key: Key) {
        let facts = self.facts_for(key.1);
        let Some(m) = self.strips.get_mut(&key) else {
            return;
        };
        let p = m.files.publish(&facts);
        let summary = p.summary;
        m.set_question(p.question);
        m.view = Some(View {
            rows: p.rows.iter().map(row_dto).collect(),
            counts: dto::StripCounts {
                attachments: u32_of(summary.files + summary.folders),
                sendable: u32_of(p.sendable),
                refused: u32_of(summary.refused),
                messages: u32_of(summary.messages + summary.caption_messages),
                planned: p.planned,
            },
            hint: summary.hint.clone(),
            summary: dto::StripSummary {
                files: u32_of(summary.files),
                folders: u32_of(summary.folders),
                refused: u32_of(summary.refused),
                messages: u32_of(summary.messages),
                lead_text: summary.lead_text,
                text: summary.text,
            },
        });
    }

    fn refresh_question(&mut self, key: Key) {
        let rule = self.facts_for(key.1).rule;
        if let Some(m) = self.strips.get_mut(&key) {
            let change = m.files.question(rule);
            m.set_question(change);
        }
    }

    /// Does what the machine says: shows the strip again, runs its work, sets the notices.
    fn apply(&mut self, key: Key, changed: Changed) {
        let Changed {
            work,
            publish,
            question,
            location_closed,
            notice,
            error,
            warnings,
            reply,
            ..
        } = changed;
        for w in warnings {
            match w {
                FolderWarn::Pack(e) => tracing::warn!(error = %e, "a folder could not be packed"),
                FolderWarn::Read(e) => tracing::warn!(error = %e, "a folder could not be read"),
            }
        }
        if location_closed && let Some(m) = self.strips.get_mut(&key) {
            m.location = None;
        }
        if publish {
            self.republish(key);
        } else if question {
            self.refresh_question(key);
        }
        for item in work {
            self.run_work(key, item);
        }
        let mut replan = None;
        if let Some(m) = self.strips.get_mut(&key) {
            // A send refused as a whole brings its quote back (N9): kept for a later send and
            // told to the client, which opens the reply when it has none.
            if let Some(r) = reply.filter(|r| r.0 > 0) {
                replan = m.restore_reply(r.0);
            }
            if let Some(e) = error {
                m.error = (!e.is_empty()).then_some(e);
            }
            if let Some(n) = notice {
                m.notice = (!n.is_empty()).then_some(n);
            }
        }
        // Whether the files can carry the quote is part of the plan (n3).
        if let Some(ch) = replan {
            self.apply(key, ch);
        }
    }

    /// What a folder job reports, to the hub's inbox; `false` once the client is gone.
    fn reporter(&self, key: Key) -> Option<impl Fn(FolderEvent) -> bool + Send + Clone + 'static> {
        let tx = self.feed.clone()?;
        let gone = self.gone_flag(key.0);
        Some(move |event: FolderEvent| {
            if gone.load(Ordering::Relaxed) {
                return false;
            }
            tx.send(HubMsg::Strip {
                conn: key.0,
                chat: key.1,
                news: news_of(event),
            })
            .is_ok()
        })
    }

    fn run_work(&mut self, key: Key, work: FilesWork) {
        let (conn, chat) = key;
        match work {
            FilesWork::Plan(c, request) => {
                if let Some(i) = self.by_chat.get(&c).copied()
                    && let Some(s) = self.slots[i].as_mut()
                {
                    s.source.plan_files(c, request);
                }
            }
            FilesWork::Release(paths) => {
                for p in &paths {
                    self.app.release_pasted(p);
                }
            }
            FilesWork::Stop(ids) => self.folder_jobs.stop(&ids),
            FilesWork::Look(files) => {
                let Some(tx) = self.feed.clone() else { return };
                let gone = self.gone_flag(conn);
                self.app.runtime().spawn_blocking(move || {
                    let facts: Vec<(u64, FileFacts)> = files
                        .into_iter()
                        .map(|(id, p)| (id, facts_of(attach::look(&p))))
                        .collect();
                    if gone.load(Ordering::Relaxed) {
                        return;
                    }
                    let _ = tx.send(HubMsg::Strip {
                        conn,
                        chat,
                        news: StripNews::Facts(facts),
                    });
                });
            }
            FilesWork::Count { id, path } => {
                if let Some(report) = self.reporter(key) {
                    self.folder_jobs.count(&self.app, id, path, report);
                }
            }
            FilesWork::List(job) => {
                if let Some(report) = self.reporter(key) {
                    self.folder_jobs.list(&self.app, job.id, job.path, report);
                }
            }
            FilesWork::Pack(jobs) => {
                if let Some(report) = self.reporter(key) {
                    let jobs = jobs.into_iter().map(|j| (j.id, j.path, j.name)).collect();
                    self.folder_jobs.pack(&self.app, jobs, report);
                }
            }
        }
    }

    /// A worker thread's or a folder job's result for a strip.
    pub(super) fn on_strip_news(&mut self, conn: u32, chat: ConversationId, news: StripNews) {
        let key = (conn, chat);
        if !self.strips.contains_key(&key) {
            // The client left while the archive was being finished (N2): nobody will take it.
            release_orphan_archive(&news, |p| {
                self.app.release_pasted(p);
            });
            return;
        }
        if let StripNews::Done(id, _) = &news {
            self.folder_jobs.done(*id);
        }
        let Some(m) = self.strips.get_mut(&key) else {
            return;
        };
        let changed = match news {
            StripNews::Facts(f) => m.files.facts_ready(&f),
            StripNews::Progress(id, c) => m.files.folder_progress(id, c),
            StripNews::Done(id, d) => m.files.folder_done(id, d),
        };
        self.apply(key, changed);
    }

    /// The answers of the core a slot source holds for the strips of its chat: plans (to every
    /// strip of the chat, each of which replans when its own request was displaced, design
    /// 2.5), refusals and finished sends (to the strip that sent the request).
    pub(super) fn drain_slot(&mut self, i: usize) {
        self.drain_slot_now(i);
        // A slot kept alive only for its requests goes with the last answer.
        self.reap_slot(i);
    }

    fn drain_slot_now(&mut self, i: usize) {
        let Some(slot) = self.slots.get_mut(i).and_then(Option::as_mut) else {
            return;
        };
        let Some(chat) = slot.chat else { return };
        let mut refused = Vec::new();
        while let Some(r) = slot.source.take_refused_files() {
            refused.push(r);
        }
        let finished = slot.source.take_finished_sends();
        let plan = slot.source.take_file_plan();
        let failed = slot.source.take_plan_failure();
        for r in refused {
            self.route_refused(r);
        }
        for f in finished {
            self.route_finished(f);
        }
        if plan.is_none() && failed.is_none() {
            return;
        }
        let keys: Vec<Key> = self
            .strips
            .keys()
            .filter(|k| k.1 == chat)
            .copied()
            .collect();
        for key in &keys {
            if let Some(a) = &plan
                && let Some(m) = self.strips.get_mut(key)
            {
                let ch = m.files.plan_ready(a);
                self.apply(*key, ch);
            }
            if let Some(serial) = failed
                && let Some(m) = self.strips.get_mut(key)
            {
                let ch = m.files.plan_failed(serial);
                self.apply(*key, ch);
            }
        }
        for key in keys {
            if let Some(m) = self.strips.get_mut(&key) {
                let ch = m.files.replan();
                self.apply(key, ch);
            }
        }
    }

    fn route_refused(&mut self, refused: RefusedSend) {
        let Some(&key) = self.requests.get(&refused.request) else {
            return;
        };
        match refused.resent_request {
            Some(again) => {
                self.requests.insert(again, key);
            }
            None => {
                self.requests.remove(&refused.request);
            }
        }
        let app = self.app.clone();
        let Some(m) = self.strips.get_mut(&key) else {
            // The strip is gone (its client left): nobody takes files back, the pasted ones
            // of the request go now or with the request that sent them again.
            let none = std::collections::HashSet::new();
            let gone = self
                .orphans
                .refused(refused.request, &none, refused.resent_request);
            for p in gone {
                self.app.release_pasted(&p);
            }
            return;
        };
        let chat = key.1;
        let ch = m
            .files
            .restore_refused(refused, chat, false, |p| app.is_pasted(p));
        self.apply(key, ch);
    }

    fn route_finished(&mut self, f: FinishedSend) {
        let Some(key) = self.requests.remove(&f.request) else {
            return;
        };
        let Some(m) = self.strips.get_mut(&key) else {
            for p in self.orphans.finished(f.request, f.outcome) {
                self.app.release_pasted(&p);
            }
            return;
        };
        let ch = m.files.sends_finished(&[f]);
        self.apply(key, ch);
    }

    /// Sends `strip.changed` to the owner of every strip whose state differs from what it
    /// was told last.
    pub(super) fn flush_strips(&mut self) {
        let keys: Vec<Key> = self.strips.keys().copied().collect();
        for key in keys {
            let prep = self.preparing_of(key.1);
            let Some(m) = self.strips.get(&key) else {
                continue;
            };
            let Some(st) = m.state(key.1, prep) else {
                continue;
            };
            if m.sent.as_ref() == Some(&st) {
                continue;
            }
            if let Some(c) = self.conns.get(&key.0) {
                c.tx.send(rpc::notification(method::STRIP_CHANGED, &st));
            }
            if let Some(m) = self.strips.get_mut(&key) {
                m.sent = Some(st);
            }
        }
        self.reap_machines();
    }

    /// Gives the origin back of every strip that holds nothing, shows nothing the client was
    /// not told, waits for no answer of the core and has no open paste: `strip.get`,
    /// `strip.context` and a send of text alone made them, and a client lives for days.
    fn reap_machines(&mut self) {
        let waiting: BTreeSet<Key> = self.requests.values().copied().collect();
        let pasting: BTreeSet<Key> = self.uploads.values().copied().collect();
        let empty: Vec<Key> = self
            .strips
            .iter()
            .filter(|(key, m)| {
                m.files.strip().rows().is_empty()
                    && m.folder_q.is_none()
                    && m.location.is_none()
                    && !waiting.contains(*key)
                    && !pasting.contains(*key)
                    && m.sent.is_some()
                    && self.preparing_of(key.1) == (0, 0)
            })
            .map(|(key, _)| *key)
            .collect();
        for key in empty {
            if let Some(m) = self.strips.remove(&key) {
                self.origins.give(m.k);
            }
        }
    }

    /// A client left (design 2.9): its open uploads go, its folder jobs stop, the pasted files
    /// it did not send are released (the ones in flight belong to the core and its source),
    /// its origins return to the free list and its routing is forgotten.
    pub(super) fn drop_strips_of(&mut self, conn: u32) {
        self.abort_uploads(|(c, _)| c == conn);
        let keys: Vec<Key> = self
            .strips
            .keys()
            .filter(|k| k.0 == conn)
            .copied()
            .collect();
        for key in keys {
            if let Some(mut m) = self.strips.remove(&key) {
                self.orphans.absorb(m.files.take_pasted_out());
                let files = m.files.strip().files();
                let ids: Vec<u64> = files.iter().map(|f| f.id).collect();
                self.folder_jobs.stop(&ids);
                for f in files {
                    self.app.release_pasted(&f.path);
                }
                self.origins.give(m.k);
            }
        }
    }

    /// `chat.close`: the open uploads of that client's chat end (a continuation could only
    /// answer `UNKNOWN_CHAT`), so the cap of 8 counts only the uploads of open chats (n7).
    pub(super) fn abort_uploads_of_chat(&mut self, conn: u32, chat: ConversationId) {
        self.abort_uploads(|k| k == (conn, chat));
    }

    fn abort_uploads(&mut self, which: impl Fn(Key) -> bool) {
        let tokens: Vec<u64> = self
            .uploads
            .iter()
            .filter(|(_, k)| which(**k))
            .map(|(t, _)| *t)
            .collect();
        for t in tokens {
            self.uploads.remove(&t);
            self.app.abort_paste_upload(t);
        }
    }

    /// The uploads not continued within the idle time are deleted (the tick).
    pub(super) fn expire_uploads(&mut self) {
        if self.uploads.is_empty() {
            return;
        }
        for t in self.app.expire_paste_uploads() {
            self.uploads.remove(&t);
        }
    }

    /// `chat.open` of a chat whose strip was parked by `chat.close` (the machine stayed): the
    /// strip is told again when it has files, and replans against the new source.
    pub(super) fn wake_strip(&mut self, conn: u32, chat: ConversationId) {
        let key = (conn, chat);
        let Some(m) = self.strips.get_mut(&key) else {
            return;
        };
        if m.files.strip().files().is_empty() {
            return;
        }
        m.sent = None;
        let ch = m.files.replan();
        self.apply(key, ch);
        self.refresh_rules(chat);
    }

    /// `strip.thumb`: a small picture of a local picture row of the caller's strip, made on the
    /// decode pool within the preview cap (design 2.7). The path is checked again (a link can
    /// change), and the file must be a regular file read without following a link.
    pub(super) fn strip_thumb(&mut self, conn: u32, id: &Value, p: Value) -> Result<(), RpcError> {
        let p: dto::StripRowParams = params(p)?;
        let chat = ConversationId(p.chat);
        self.require_open(conn, chat)?;
        let Some(m) = self.strips.get(&(conn, chat)) else {
            return Err(RpcError::new(error::NOT_FOUND, "no such row"));
        };
        let Some(file) = m
            .files
            .strip()
            .files()
            .iter()
            .find(|f| f.id & ID_MASK == p.id)
        else {
            return Err(RpcError::new(error::NOT_FOUND, "no such row"));
        };
        if !file.picture {
            return Err(RpcError::new(error::NOT_FOUND, "the row is no picture"));
        }
        let path = file.path.clone();
        let own = !self.app.is_pasted(&path);
        let guard = self.guard.clone();
        let gone = self.gone_flag(conn);
        let pool = self
            .pool
            .as_ref()
            .ok_or_else(|| RpcError::new(error::UNAVAILABLE, "no decode pool"))?;
        let ticket = self.deferred.add(conn, id.clone(), ANSWER_TIMEOUT);
        let job = Job {
            ticket,
            run: Box::new(move || {
                // Resolve once, check what was resolved, open exactly that without following
                // a link at any component (N7).
                let not_found = || RpcError::new(error::NOT_FOUND, "no picture");
                let canon = path.canonicalize().map_err(|_| not_found())?;
                if own {
                    guard.check(std::slice::from_ref(&canon))?;
                }
                crate::media::strip_thumb(&canon).and_then(ok)
            }),
            gone,
            deadline: Instant::now() + ANSWER_TIMEOUT,
        };
        pool.submit(job).inspect_err(|_| {
            self.deferred.take(ticket);
        })
    }

    /// `strip.paste`: one chunk of a pasted file (design 2.7, C3).
    fn strip_paste(&mut self, conn: u32, p: dto::StripPasteParams) -> Answer {
        use base64::Engine as _;
        let chat = ConversationId(p.chat);
        let key = self.ensure_strip(conn, chat)?;
        // 4 MiB raw is 5592408 base64 characters: refuse before decoding anything.
        if p.data.len() > PASTE_CHUNK.div_ceil(3) * 4 {
            return Err(RpcError::new(
                rpc::code::INVALID_PARAMS,
                "the chunk is over 4 MiB",
            ));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(p.data.as_bytes())
            .map_err(|_| RpcError::new(rpc::code::INVALID_PARAMS, "the data is not base64"))?;
        if bytes.len() > PASTE_CHUNK {
            return Err(RpcError::new(
                rpc::code::INVALID_PARAMS,
                "the chunk is over 4 MiB",
            ));
        }
        let paste_error = |e: kourier_app::media::MediaError| match e {
            kourier_app::media::MediaError::Budget => {
                RpcError::new(error::BUSY, "too many pasted files")
            }
            kourier_app::media::MediaError::InvalidName => {
                RpcError::new(rpc::code::INVALID_PARAMS, "not a usable file name")
            }
            kourier_app::media::MediaError::NoUpload => {
                RpcError::new(error::NOT_FOUND, "no such upload")
            }
            _ => RpcError::new(error::UNAVAILABLE, "pasting is not available"),
        };
        let token = match p.upload {
            Some(t) => {
                if self.uploads.get(&t) != Some(&key) {
                    return Err(RpcError::new(error::NOT_FOUND, "no such upload"));
                }
                // An empty chunk only ends an open upload (N1): it costs a call, not a file.
                if bytes.is_empty() && !p.last {
                    return Err(RpcError::new(rpc::code::INVALID_PARAMS, "an empty chunk"));
                }
                t
            }
            None => {
                if bytes.is_empty() {
                    return Err(RpcError::new(
                        rpc::code::INVALID_PARAMS,
                        "nothing was pasted",
                    ));
                }
                // Every open upload holds a directory and a file descriptor (N1).
                if self.uploads.values().filter(|k| k.0 == conn).count() >= MAX_OPEN_UPLOADS {
                    return Err(RpcError::new(error::BUSY, "too many open uploads"));
                }
                let name = p
                    .name
                    .as_deref()
                    .and_then(|n| Path::new(n).file_name())
                    .and_then(|n| n.to_str())
                    .filter(|n| !n.is_empty() && *n != "." && *n != "..")
                    .map(str::to_owned)
                    .unwrap_or_else(kourier_viewmodel::files::composer::pasted_name);
                let t = self.app.begin_paste_upload(&name).map_err(paste_error)?;
                self.uploads.insert(t, key);
                t
            }
        };
        if let Err(e) = self.app.append_paste_upload(token, &bytes) {
            self.uploads.remove(&token);
            self.app.abort_paste_upload(token);
            return Err(paste_error(e));
        }
        if !p.last {
            return ok(dto::StripPasteResult {
                upload: Some(token),
                id: None,
            });
        }
        self.uploads.remove(&token);
        let path = match self.app.finish_paste_upload(token) {
            Ok(path) => path,
            Err(e) => {
                self.app.abort_paste_upload(token);
                return Err(paste_error(e));
            }
        };
        let Some(m) = self.strips.get_mut(&key) else {
            self.app.release_pasted(&path);
            return Err(RpcError::new(error::UNKNOWN_CHAT, "the chat is not open"));
        };
        let ch = m.files.add(vec![path.clone()], true);
        let id = self.strips.get(&key).and_then(|m| {
            m.files
                .strip()
                .files()
                .iter()
                .find(|f| f.path == path)
                .map(|f| f.id & ID_MASK)
        });
        self.apply(key, ch);
        match id {
            Some(id) => ok(dto::StripPasteResult {
                upload: None,
                id: Some(id),
            }),
            None => {
                self.app.release_pasted(&path);
                Err(RpcError::new(
                    rpc::code::INVALID_PARAMS,
                    "the file was not accepted",
                ))
            }
        }
    }

    /// The caption and the quote of the composer, told to the strip.
    fn set_context(&mut self, key: Key, text: &str, reply: Option<i64>) {
        let chat = key.1;
        let (max, parsed) = self
            .slot_of(chat)
            .map(|s| {
                (
                    s.source
                        .max_text_bytes(chat)
                        .and_then(|m| usize::try_from(m).ok()),
                    s.source.markdown_body_len(chat, text),
                )
            })
            .unwrap_or((None, 0));
        // The rule "longer than one message" counts the parsed body (design 2.6): the
        // machine compares the typed text with a limit, so a long body passes 0.
        let long = max.is_some_and(|m| parsed > m).then_some(0usize);
        let Some(m) = self.strips.get_mut(&key) else {
            return;
        };
        let reply = m.context_reply(reply.filter(|r| *r > 0).unwrap_or(0));
        let reply_changed = m.reply != reply;
        m.reply = reply;
        m.files.set_reply(reply);
        let ch = m.files.set_caption(text, long);
        self.apply(key, ch);
        if reply_changed && let Some(m) = self.strips.get_mut(&key) {
            let ch = m.files.replan();
            self.apply(key, ch);
        }
    }

    /// Sends what the press decided: the paths are checked once more (a link can change),
    /// then they go to the chat's source with the Markdown caption.
    fn dispatch_files(&mut self, key: Key, send: LocationSend) -> Result<(), RpcError> {
        let chat = key.1;
        let own: Vec<PathBuf> = send
            .paths
            .iter()
            .filter(|p| !self.app.is_pasted(p))
            .cloned()
            .collect();
        if let Err(e) = self.check_paths(&own) {
            if let Some(m) = self.strips.get_mut(&key) {
                m.error = Some(e.message.clone());
            }
            return Err(e);
        }
        let reply = self
            .strips
            .get(&key)
            .filter(|m| m.reply > 0)
            .map(|m| MessageId(m.reply));
        let slot = self.chat_slot(chat)?;
        let LocationSend {
            paths,
            as_file,
            with_location,
            text,
        } = send;
        let result =
            slot.source
                .send_files_markdown(chat, paths, as_file, with_location, &text, reply);
        slot.dirty = true;
        match result {
            Ok(request) => {
                self.requests.insert(request, key);
                if let Some(m) = self.strips.get_mut(&key) {
                    m.reply = 0;
                    m.restored_reply = None;
                    m.files.set_reply(0);
                    let ch = m.files.sent(request);
                    self.apply(key, ch);
                }
                Ok(())
            }
            Err(e) => {
                if let Some(m) = self.strips.get_mut(&key) {
                    let ch = m.files.send_failed(&e);
                    self.apply(key, ch);
                }
                Err(RpcError::new(error::SEND_REFUSED, e.to_string()))
            }
        }
    }

    /// The `strip.*` requests.
    pub(super) fn strip_call(&mut self, conn: u32, name: &str, p: Value) -> Answer {
        match name {
            method::STRIP_ADD => {
                let p: dto::StripAddParams = params(p)?;
                let key = self.ensure_strip(conn, ConversationId(p.chat))?;
                let paths: Vec<PathBuf> = p.paths.iter().map(PathBuf::from).collect();
                self.check_paths(&paths)?;
                let count = |h: &Hub| {
                    h.strips
                        .get(&key)
                        .map_or(0, |m| m.files.strip().files().len())
                };
                let before = count(self);
                let Some(m) = self.strips.get_mut(&key) else {
                    return Err(not_built());
                };
                let ch = m.files.add(paths, false);
                self.apply(key, ch);
                ok(dto::StripAddResult {
                    added: u32_of(count(self).saturating_sub(before)),
                })
            }
            method::STRIP_PASTE => {
                let p: dto::StripPasteParams = params(p)?;
                self.strip_paste(conn, p)
            }
            // (`strip.thumb` is answered later, off the hub's thread: `strip_thumb`.)
            method::STRIP_REMOVE | method::STRIP_AS_FILE => {
                let (chat, id, as_file) = if name == method::STRIP_REMOVE {
                    let p: dto::StripRowParams = params(p)?;
                    (p.chat, p.id, None)
                } else {
                    let p: dto::StripAsFileParams = params(p)?;
                    (p.chat, p.id, Some(p.as_file))
                };
                let key = self.ensure_strip(conn, ConversationId(chat))?;
                let Some(m) = self.strips.get_mut(&key) else {
                    return Err(not_built());
                };
                let Some(index) = m.index_of(id) else {
                    return Err(RpcError::new(error::NOT_FOUND, "no such row"));
                };
                let ch = match as_file {
                    None => m.files.remove(index),
                    Some(v) => m.files.set_as_file(index, v),
                };
                self.apply(key, ch);
                ok(dto::Empty {})
            }
            method::STRIP_CLEAR => {
                let p: dto::ChatParams = params(p)?;
                let key = self.ensure_strip(conn, ConversationId(p.chat))?;
                if let Some(m) = self.strips.get_mut(&key) {
                    m.restored_reply = None;
                    let ch = m.files.clear();
                    self.apply(key, ch);
                }
                ok(dto::Empty {})
            }
            method::STRIP_GET => {
                let p: dto::ChatParams = params(p)?;
                let key = self.ensure_strip(conn, ConversationId(p.chat))?;
                let prep = self.preparing_of(key.1);
                let Some(m) = self.strips.get_mut(&key) else {
                    return Err(not_built());
                };
                let Some(st) = m.state(key.1, prep) else {
                    return Err(not_built());
                };
                m.sent = Some(st.clone());
                ok(st)
            }
            method::STRIP_CONTEXT => {
                let p: dto::StripContextParams = params(p)?;
                let key = self.ensure_strip(conn, ConversationId(p.chat))?;
                self.set_context(key, &p.text, p.reply_to);
                ok(dto::Empty {})
            }
            method::STRIP_ANSWER_FOLDERS => {
                let p: dto::StripAnswerFoldersParams = params(p)?;
                if !matches!(p.answer.as_str(), "add" | "zip" | "back" | "cancel") {
                    return Err(RpcError::new(rpc::code::INVALID_PARAMS, "unknown answer"));
                }
                let key = self.ensure_strip(conn, ConversationId(p.chat))?;
                let Some(m) = self.strips.get_mut(&key) else {
                    return Err(not_built());
                };
                if m.folder_q.is_none() {
                    return Err(RpcError::new(error::NOT_FOUND, "no folder question stands"));
                }
                let ch = m.files.answer_folders(&p.answer);
                self.apply(key, ch);
                ok(dto::Empty {})
            }
            method::STRIP_ANSWER_LOCATION => {
                let p: dto::StripAnswerLocationParams = params(p)?;
                let answer = match p.answer.as_str() {
                    "send" => Some(LocationAnswer::Send),
                    "hold" => Some(LocationAnswer::Hold),
                    "dismiss" => None,
                    _ => return Err(RpcError::new(rpc::code::INVALID_PARAMS, "unknown answer")),
                };
                let remember = match p.remember.as_deref() {
                    None => None,
                    Some(word) => Some(location_files_of(
                        LocationPref::from_word(word).ok_or_else(|| {
                            RpcError::new(rpc::code::INVALID_PARAMS, "unknown choice")
                        })?,
                    )),
                };
                let key = self.ensure_strip(conn, ConversationId(p.chat))?;
                let Some(m) = self.strips.get_mut(&key) else {
                    return Err(not_built());
                };
                let Some(answer) = answer else {
                    m.files.dismiss_location();
                    m.location = None;
                    return ok(dto::StripAnswerLocationResult {
                        applied: false,
                        sent: false,
                    });
                };
                let (step, ch) = m.files.answer_location(answer);
                self.apply(key, ch);
                let (applied, sent) = match step {
                    LocationStep::NoQuestion => (false, false),
                    LocationStep::Stale(again) => {
                        if let Some(m) = self.strips.get_mut(&key) {
                            m.location = again;
                        }
                        (false, false)
                    }
                    LocationStep::Nothing => (true, false),
                    LocationStep::Send(send) => {
                        self.dispatch_files(key, send)?;
                        (true, true)
                    }
                };
                if applied && let Some(choice) = remember {
                    self.set_location_files(choice);
                }
                ok(dto::StripAnswerLocationResult { applied, sent })
            }
            method::STRIP_SEND => {
                let p: dto::StripSendParams = params(p)?;
                let key = self.ensure_strip(conn, ConversationId(p.chat))?;
                self.set_context(key, &p.text, p.reply_to);
                let pref = self.location_pref();
                let Some(m) = self.strips.get_mut(&key) else {
                    return Err(not_built());
                };
                let step = m.files.send(key.1, &p.text, pref);
                let step = match step {
                    SendStep::Text => "text",
                    SendStep::Busy => "busy",
                    SendStep::Wait => {
                        let hint = m.files.hint();
                        m.notice = (!hint.is_empty()).then_some(hint);
                        "wait"
                    }
                    SendStep::Ask(q) => {
                        m.location = Some(q);
                        self.republish(key);
                        "asked"
                    }
                    SendStep::Held => {
                        let held = m.files.held_notice();
                        m.notice = (!held.is_empty()).then_some(held);
                        self.republish(key);
                        "held"
                    }
                    SendStep::Files(send) => {
                        self.dispatch_files(key, send)?;
                        "sent"
                    }
                };
                ok(dto::StripSendResult {
                    step: step.to_owned(),
                })
            }
            _ => Err(RpcError::new(
                rpc::code::METHOD_NOT_FOUND,
                format!("no method {name}"),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> (tempfile::TempDir, Vec<PathBuf>) {
        let t = tempfile::tempdir().expect("tempdir");
        let d = t.path();
        for sub in [
            "data/kourier",
            "data/kourier-vscode",
            "data/other",
            "cfg/kourier",
            "run/kourier-x",
        ] {
            std::fs::create_dir_all(d.join(sub)).expect("mkdir");
        }
        let p = d.to_path_buf();
        let env = move |v: &str| -> Option<OsString> {
            match v {
                "XDG_DATA_HOME" => Some(p.join("data").into()),
                "XDG_CONFIG_HOME" => Some(p.join("cfg").into()),
                "XDG_RUNTIME_DIR" => Some(p.join("run").into()),
                "HOME" => Some(p.clone().into()),
                _ => None,
            }
        };
        let roots = kourier_roots(&env, Path::new("/nowhere"));
        (t, roots)
    }

    #[test]
    fn the_roots_are_every_kourier_profile_and_nothing_else() {
        let (t, roots) = tree();
        let d = t.path().canonicalize().expect("canon");
        assert!(roots.contains(&d.join("data/kourier")));
        assert!(roots.contains(&d.join("data/kourier-vscode")));
        assert!(roots.contains(&d.join("cfg/kourier")));
        assert!(roots.contains(&d.join("run/kourier-x")));
        assert!(!roots.iter().any(|r| r.ends_with("other")));
    }

    #[test]
    fn paths_inside_any_profile_or_holding_one_are_refused() {
        let (t, roots) = tree();
        let d = t.path().canonicalize().expect("canon");
        std::fs::write(d.join("data/kourier/core.db"), b"x").expect("write");
        std::fs::write(d.join("data/other/ok.txt"), b"x").expect("write");
        assert!(check_path(&d.join("data/kourier/core.db"), &roots).is_err());
        assert!(check_path(&d.join("data/kourier-vscode/new.bin"), &roots).is_err());
        assert!(check_path(&d.join("data/kourier"), &roots).is_err());
        // A folder that holds a profile.
        assert!(check_path(&d.join("data"), &roots).is_err());
        assert!(check_path(&d, &roots).is_err());
        // An ordinary file and a path that does not exist.
        assert!(check_path(&d.join("data/other/ok.txt"), &roots).is_ok());
        assert!(check_path(&d.join("data/other/missing"), &roots).is_ok());
    }

    #[test]
    fn a_link_into_a_profile_is_refused_by_its_canonical_form() {
        let (t, roots) = tree();
        let d = t.path().canonicalize().expect("canon");
        std::fs::write(d.join("data/kourier/key"), b"x").expect("write");
        std::os::unix::fs::symlink(d.join("data/kourier/key"), d.join("data/other/link"))
            .expect("link");
        std::os::unix::fs::symlink(d.join("data/kourier"), d.join("data/other/dirlink"))
            .expect("link");
        assert!(check_path(&d.join("data/other/link"), &roots).is_err());
        assert!(check_path(&d.join("data/other/dirlink"), &roots).is_err());
    }

    #[test]
    fn an_archive_finished_after_its_client_left_is_released() {
        let archive = PathBuf::from("/cache/outgoing/x/Docs.zip");
        let packed = StripNews::Done(
            1,
            FolderResult::Packed(archive.clone(), Ok(PackedFolder::default())),
        );
        let mut got = Vec::new();
        release_orphan_archive(&packed, |p| got.push(p.to_path_buf()));
        assert_eq!(got, vec![archive.clone()]);
        // A failed or cancelled pack made no archive; a count or a fact is no archive.
        let mut none = Vec::new();
        for news in [
            StripNews::Done(
                1,
                FolderResult::Packed(archive, Err(FolderFailure::Cancelled)),
            ),
            StripNews::Done(1, FolderResult::Counted(Err(FolderFailure::Empty))),
            StripNews::Facts(Vec::new()),
        ] {
            release_orphan_archive(&news, |p| none.push(p.to_path_buf()));
        }
        assert!(none.is_empty(), "{none:?}");
    }

    #[test]
    fn the_network_rules_reach_every_strip_of_the_chat_and_only_that_chat() {
        let (a, b) = (ConversationId(1), ConversationId(2));
        let mut strips = HashMap::new();
        for (key, chat) in [((1, a), a), ((2, a), a), ((1, b), b)] {
            let mut files = ComposerFiles::new();
            files.set_origin(u64::from(key.0) << 24);
            // A strip made before the chat's detail loaded: no rules.
            files.switch(chat, None);
            files.add(vec![PathBuf::from("/tmp/tool.exe")], false);
            strips.insert(key, Machine::new(files, key.0));
        }
        let notes = |strips: &HashMap<Key, Machine>, key: Key| -> Vec<String> {
            let mut m = strips.get(&key).expect("machine").files.strip().rows();
            m.drain(..).map(|r| r.note).collect()
        };
        assert_eq!(notes(&strips, (1, a)), vec![String::new()]);
        let rules = StripRules {
            hard_to_save: ["exe".to_owned()].into(),
            network: "Signal".into(),
        };
        let changed = set_chat_rules(&mut strips, a, &rules);
        assert_eq!(
            changed.len(),
            2,
            "both strips of the chat, none of the other"
        );
        assert!(changed.iter().all(|(_, c)| c.publish), "they show it again");
        for key in [(1, a), (2, a)] {
            assert!(notes(&strips, key)[0].contains("Signal"), "{key:?}");
        }
        assert_eq!(notes(&strips, (1, b)), vec![String::new()]);
    }

    #[test]
    fn check_path_fails_closed_and_refuses_the_kernels_trees() {
        let (t, roots) = tree();
        for p in [
            "/proc/self/environ",
            "/dev/null",
            "/sys/kernel",
            "/proc",
            "/dev",
        ] {
            assert!(check_path(Path::new(p), &roots).is_err(), "{p}");
        }
        // A link to a device is refused by its canonical form.
        let d = t.path().canonicalize().expect("canon");
        std::os::unix::fs::symlink("/dev/null", d.join("data/other/null")).expect("link");
        assert!(check_path(&d.join("data/other/null"), &roots).is_err());
        // A path below a directory that cannot be entered cannot be resolved: refused, where
        // a missing path stays fine.
        use std::os::unix::fs::PermissionsExt;
        let locked = d.join("data/other/locked");
        std::fs::create_dir(&locked).expect("mkdir");
        std::fs::write(locked.join("f.txt"), b"x").expect("write");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        let below = check_path(&locked.join("f.txt"), &roots);
        // (Restored before the assertion and before the temp dir goes.)
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        // A process that ignores modes (root) cannot be made to fail here.
        let ignores_modes = std::fs::read_dir(&locked).is_ok() && {
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).ok();
            let r = std::fs::read_dir(&locked).is_ok();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).ok();
            r
        };
        if !ignores_modes {
            assert!(below.is_err(), "a path that cannot be resolved is refused");
        }
        assert!(check_path(&d.join("data/other/missing"), &roots).is_ok());
    }

    #[test]
    fn a_quote_given_back_replans_and_is_cleared_by_the_clients_next_context() {
        let mut files = ComposerFiles::new();
        files.switch(ConversationId(7), None);
        let _ = files.add(vec![PathBuf::from("/t/a.txt")], false);
        let mut m = Machine::new(files, 1);
        let ch = m.restore_reply(42).expect("no quote yet: it is taken");
        assert_eq!((m.reply, m.restored_reply), (42, Some(42)));
        let asked = ch
            .work
            .iter()
            .any(|w| matches!(w, FilesWork::Plan(_, r) if r.reply));
        assert!(asked, "the plan is asked for with the quote: {ch:?}");
        // A quote of the client's own stays, and nothing is given back over it (r3).
        assert!(m.restore_reply(43).is_none());
        assert_eq!((m.reply, m.restored_reply), (42, Some(42)));
        // A context without a quote that the client sent before it heard of 42 keeps it (r2)…
        assert_eq!(m.context_reply(0), 42);
        assert_eq!(m.restored_reply, Some(42));
        // …and once the state that carries 42 went out, the client's "none" is its answer.
        m.view = Some(View {
            rows: Vec::new(),
            summary: dto::StripSummary {
                files: 1,
                folders: 0,
                refused: 0,
                messages: 1,
                lead_text: false,
                text: String::new(),
            },
            counts: dto::StripCounts {
                attachments: 1,
                sendable: 1,
                refused: 0,
                messages: 1,
                planned: false,
            },
            hint: String::new(),
        });
        m.sent = m.state(ConversationId(7), (0, 0));
        assert_eq!(m.sent.as_ref().and_then(|s| s.reply_to), Some(42));
        assert_eq!(m.context_reply(0), 0);
        assert_eq!(m.restored_reply, None);
        // A context with a quote clears the given-back one at once.
        let _ = m.restore_reply(44);
        assert_eq!(m.restored_reply, None, "the strip still holds 42");
        m.reply = 0;
        let _ = m.restore_reply(44);
        assert_eq!(m.context_reply(45), 45);
        assert_eq!(m.restored_reply, None);
    }

    #[test]
    fn a_path_that_exists_but_does_not_resolve_is_refused() {
        use std::os::unix::fs::symlink;
        let (t, roots) = tree();
        let d = t.path().canonicalize().expect("canon");
        let o = d.join("data/other");
        // A link to a pipe's magic link, a dangling link.
        symlink("/proc/self/fd/0", o.join("pipe.png")).expect("link");
        symlink(o.join("nowhere"), o.join("dangling.png")).expect("link");
        // A directory link that leads into the open fds of this process, with a real pipe.
        let (r, w) = std::io::pipe().expect("pipe");
        symlink(
            format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&r)),
            o.join("p2.png"),
        )
        .expect("link");
        symlink("/proc/self/fd", o.join("fdlink")).expect("link");
        let via = o.join(format!("fdlink/{}", std::os::fd::AsRawFd::as_raw_fd(&w)));
        for p in [o.join("pipe.png"), o.join("dangling.png"), o.join("p2.png")] {
            let e = check_path(&p, &roots).expect_err(&format!("{p:?}"));
            assert!(
                e.contains("does not resolve") || e.contains("not a file"),
                "{e}"
            );
        }
        // The magic link seen through a directory link is refused too (by whichever rule).
        assert!(check_path(&via, &roots).is_err(), "{via:?}");
        // An unlinked file's magic link reads "<path> (deleted)": a decoy file of that name
        // does not stand in for it (r1).
        let victim = o.join("victim");
        std::fs::write(&victim, b"half written").expect("write");
        let held = std::fs::File::open(&victim).expect("open");
        std::fs::remove_file(&victim).expect("unlink");
        std::fs::write(o.join("victim (deleted)"), b"decoy").expect("decoy");
        let decoyed = o.join("decoyed.png");
        symlink(
            format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&held)),
            &decoyed,
        )
        .expect("link");
        assert_eq!(
            check_path(&decoyed, &roots),
            Err("the path does not resolve"),
            "{decoyed:?}"
        );
        // A plain link to a real file still passes.
        symlink(o.join("victim (deleted)"), o.join("plain.png")).expect("link");
        assert!(check_path(&o.join("plain.png"), &roots).is_ok());
        // A path that does not exist at all stays allowed.
        assert!(check_path(&o.join("missing"), &roots).is_ok());
    }

    #[test]
    fn a_relative_kourier_home_is_absolute_like_the_paths_resolver_makes_it() {
        let t = tempfile::tempdir().expect("tempdir");
        let cwd = t.path().canonicalize().expect("canon");
        std::fs::create_dir_all(cwd.join("dev-data/kourier-x")).expect("mkdir");
        let env = |v: &str| -> Option<OsString> {
            (v == "KOURIER_HOME").then(|| OsString::from("dev-data"))
        };
        let roots = kourier_roots(&env, &cwd);
        assert!(roots.contains(&cwd.join("dev-data")), "{roots:?}");
        // The folder that holds it and the files inside it are refused.
        assert!(check_path(&cwd.join("dev-data/kourier-x/core.db"), &roots).is_err());
        assert!(check_path(&cwd.join("dev-data"), &roots).is_err());
        assert!(check_path(&cwd, &roots).is_err());
        // What `Paths` makes of the same variable is that very directory.
        let paths = kourier_app::Paths::from_env(kourier_app::Profile::default(), |k| env(k))
            .expect("paths");
        let abs = std::path::absolute("dev-data").expect("absolute");
        assert_eq!(paths.data, abs.join("kourier/data"));
        // An empty value is no home, as in `Paths`.
        let empty = |v: &str| (v == "KOURIER_HOME").then(OsString::new);
        assert!(kourier_roots(&empty, &cwd).is_empty());
    }

    #[test]
    fn relative_nul_empty_and_dotdot_paths_are_refused() {
        let (_t, roots) = tree();
        assert!(check_path(Path::new(""), &roots).is_err());
        assert!(check_path(Path::new("a/b"), &roots).is_err());
        assert!(check_path(Path::new("/tmp/a\0b"), &roots).is_err());
        assert!(check_path(Path::new("/tmp/a/../b"), &roots).is_err());
        assert!(check_path(Path::new("/tmp/a"), &roots).is_ok());
    }

    #[test]
    fn origins_come_from_a_free_list_and_run_out_at_255() {
        let mut o = Origins::default();
        let first: Vec<u32> = (0..MAX_ORIGIN).map(|_| o.take().expect("free")).collect();
        assert_eq!(first[0], 1);
        assert_eq!(first[254], 255);
        assert!(o.take().is_none(), "the 256th strip gets BUSY");
        o.give(7);
        assert_eq!(o.take(), Some(7), "a given-back origin is used again");
        assert!(o.take().is_none());
        // The ids of the strip of origin 255 still fit u64: (255 << 24) << 32.
        assert!((u64::from(MAX_ORIGIN) << 24).checked_shl(32).is_some());
        assert!(((u64::from(MAX_ORIGIN) << 24) << 32) >> 56 == 255);
    }

    #[test]
    fn two_origins_never_share_an_entry_id_range() {
        let a = (1u64 << 24) << 32;
        let b = (2u64 << 24) << 32;
        assert!(b - a >= (1u64 << 56));
    }
}
