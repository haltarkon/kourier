//! The Kourier UI: the only crate that uses cxx-qt (architecture §8). QML lives in `qml/`; view
//! logic lives in `kourier-viewmodel`; this crate holds the bridges (`App`, the list models,
//! the controllers), the event pump between the core and the Qt thread, and a small C++ shim
//! for screenshots and the Qt message handler. It is also the only crate that links KDE
//! Frameworks ([`kde`]: application data, Kirigami's defaults, KCrash; [`l10n`]: KI18n behind
//! the viewmodel's `Translator`). Debug builds add the development control channel ([`dev`],
//! `--dev-control`).
//!
//! The binary starts the app (`kourier_app::App::start`), hands its [`UiContext`] over with
//! [`set_context`] and calls [`run`]. Without a context (pure UI tests), `App` shows the
//! fixture data set or nothing.

pub mod app;
pub mod bridge;
pub mod controllers;
pub mod desktop;
#[cfg(debug_assertions)]
pub mod dev;
#[cfg(debug_assertions)]
pub mod dev_ffi;
pub mod kde;
pub mod kde_ffi;
pub mod l10n;
pub mod layout_api;
pub mod media;
pub mod models;
pub mod pump;
pub mod qtlog;
pub mod shared;

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use cxx_qt_lib::{QQmlApplicationEngine, QUrl};
use cxx_qt_lib_extras::QApplication;
use kourier_app::AppHandle;

pub use bridge::qobject::{
    AccountListModel, App, ComposerController, ConversationListModel, DividerListModel, EmojiLists,
    EmojiModel, FilterListModel, ForwardTargetListModel, GroupListModel, LayoutController,
    LoginController, MediaListModel, MemberListModel, SearchListModel, SettingsController,
    ShareTargetListModel, TabListModel, TimelineModel,
};

/// Desktop file name, Wayland `app_id` and D-Bus name.
pub use kourier_app::desktop::APP_ID;

const MAIN_QML: &str = "qrc:/qt/qml/app/kourier/qml/Main.qml";

/// Pages `--page` can open (`drawer` = the conversation list with the accounts drawer open;
/// `link` = the first login step, `qr` = the QR code after the device name was confirmed;
/// `history` = the chat scrolled up to its first message, paging older rows in; `media` = the
/// fixture's chat with a photo, a file and a voice note after sending a picture; `viewer` = the
/// image viewer over it; `compose` = the composer with attachments waiting; `files` = the
/// composer with many files of every kind at once, split into messages, one of them marked as
/// not sendable; `album` = a chat with albums of two, three, four and nine pictures;
/// `albumviewer` = the viewer stepping through an album; `viewerzoom` = the viewer on the media
/// chat's photo zoomed to 200 %; `revisions` = the edit history of a message; `compact` = the
/// list in its compact layout).
///
/// The message actions, on the fixture's showcase chats: `quotes` = replies with their quote
/// blocks (a known, a missing and a deleted original, a quoted photo) and an edited caption;
/// `menu` = the context menu of an own message; `react` = the reaction picker; `reactions` =
/// who reacted to a group message; `edit` = the composer editing the last own message; `reply`
/// = the composer replying to a photo; `delete` = the delete question; `timer` = a chat with a
/// disappearing-message timer and its menu; `placeholders` = stand-ins for view-once media
/// and other content that is not shown yet.
///
/// The account states (the fixture account ends in them): `offline`, `loggedout`,
/// `challenge` and `clock` show the banner above the conversation list.
///
/// Phase I: `originals` = the composer with a picture sent as the file it is and a file of a
/// type some apps of the network will not save; `timercustom` = the dialog for a custom
/// disappearing-message time; `clearchat` = the question before a chat's history is deleted;
/// `mediamenu` = the context menu of a message with pictures (view, delete an attachment);
/// `deleteattachment` = the question which attachment of an album to delete.
///
/// Phase J: `folder` = the question about a folder given to the composer; `folderfiles` = the
/// list after "add the files inside"; `folderzip` = two folders sent as archives, one written
/// and one being packed; `expiry` = the settings page at the choice for disappearing messages
/// while the clock is unconfirmed.
///
/// Phase M: `readmore` = a chat with one long text, shown cut with "Read more" under it.
///
/// R1 gate: `about` = the settings page with "About Kourier" opened (Kirigami Add-ons'
/// `AboutPage` fed by the application's `KAboutData`).
///
/// Calls: `calls` = a chat with a line for every state of a 1:1 call (missed, declined,
/// answered on another device, made from the phone, unanswered, and one that rings now).
///
/// History import (step S5): `unavailable` = a chat of imported attachments that cannot be
/// had: a picture, a file, a sticker and an album of four "Not available on this device", a
/// picture and a file "No longer available", and a picture that downloads on a click.
///
/// People pages (P1): `person` = the chat of one contact with the details panel open: her
/// picture, name, about text, number, disappearing timer and the groups she shares; P2: `group` =
/// a group chat with the details panel open on the group's page: picture, name, description,
/// disappearing timer (read-only, with its reason), the members and the group's rules.
///
/// History transfer (architecture §14.2 item 14): `transferwait`, `transferdownload` and
/// `transferread` = the main window right after a link, its transfer in the account banner
/// while the phone is asked, while the history downloads and while it is read, with its
/// counts (the page links the fixture account itself, the link page closes once the core
/// has the account, and the transfer stays in that state); `transferupdate` = the main
/// window with the banner of the update after a link (profiles and groups still left);
/// `transferbanner` = the main window after a restart in the middle of a
/// download, the transfer in the account banner; `transferfailed` = the main window with
/// the banner of a failed transfer; `transferask` = the settings page with the question
/// "Remove and Link Again?" of "Transfer History from Phone…".
///
/// Archived chats (A1): `archive` = the chat list opened on "Archived Chats" (the Back arrow, the
/// line that says these chats come back, the fixture's one archived chat), once the entry of
/// the list has said that there is one.
///
/// Location in sent files (LOC): `location` = the question before a located video is sent,
/// over the composer (Send was pressed); `locationmany` = the same question for two located
/// videos with a plain file beside them; `locationnever` = "Never send" set: a located video
/// kept in the list (its reason names the setting) and a plain file that goes.
///
/// Telegram (KT-1b, on the fake that plays Telegram; nothing of Telegram is contacted): `tgwarn` =
/// the warning page of Telegram while it is off ("Before You Add Telegram"), opened from the
/// Welcome list; `tgqr` = the link page at its QR code with the other way offered; `tgcode` = the
/// phone-number way at its code step (explained by the viewmodel, with "Send a New Code");
/// `tgpassword` = the step after the code, the two-step password with its hint. The last three
/// exist on a fixture only (`kourier`'s argument parser refuses them without `--fixture`).
///
/// Blended chats: `accounts` = the list with three accounts (the fixture account, a second one
/// of the test network and one that plays WhatsApp) of which the second is hidden and has unread
/// messages; `accountsdrawer` = the side panel (wide: expanded, one account unticked; narrow: the
/// open drawer with only the first account shown, its box greyed).
/// Export Selected, step SEL: `select` = the media chat (a photo, a file, a voice note) in the selection mode
/// with about three rows selected (a picture among them) and the bar in the composer's place.
/// A10d: the chat list's own menus and the chat page's, on the fixture's first ordinary chat (no chat is
/// added): `rowmenu` = the row menu of a list row (Mark as Unread, Pin, Mute, Archive); `rowmenuoff` =
/// the same with the account's sync switch turned off through `App.setRoamingWrites` (every entry
/// greyed, the reason under them); `rowmenumuted` = the row of a chat muted for an hour (the quiet
/// line with its end above Unmute); `mutemenu` = the row menu with the Mute sub-menu open;
/// `muteuntil` = the open chat with the "Mute Until" dialog; `chatmenu` = the open chat with its
/// overflow menu; `chatmenuoff` = the same with the account's sync switch turned off (every entry
/// greyed, the reason wrapped under Archive).
pub const PAGES: [&str; 120] = [
    "welcome",
    "link",
    "qr",
    "list",
    "chat",
    "history",
    "settings",
    "drawer",
    "media",
    "viewer",
    "compose",
    "files",
    "album",
    "albumviewer",
    "viewerzoom",
    "viewerfull",
    "viewertab",
    "revisions",
    "compact",
    "quotes",
    "menu",
    "react",
    "reactions",
    "edit",
    "reply",
    "delete",
    "timer",
    "placeholders",
    "offline",
    "loggedout",
    "challenge",
    "clock",
    "originals",
    "timercustom",
    "clearchat",
    "mediamenu",
    "deleteattachment",
    "folder",
    "folderfiles",
    "folderzip",
    "expiry",
    "readmore",
    "about",
    "calls",
    "unavailable",
    "transferwait",
    "transferdownload",
    "transferread",
    "transferupdate",
    "transferbanner",
    "transferfailed",
    "transferask",
    "networks",
    "appearance",
    "filters",
    "filteredit",
    "highlight",
    "regexsearch",
    "warisk",
    "waqr",
    "waphone",
    "wacode",
    "thqr",
    "themoji",
    "tgwarn",
    "tgqr",
    "tgcode",
    "tgpassword",
    "wahistory",
    "waban",
    "walock",
    "waoff",
    "wafailed",
    "walost",
    "uploading",
    "uploadfile",
    "archive",
    "person",
    "group",
    "groupadmin",
    "chatmedia",
    "safety",
    "safetychanged",
    "share",
    "timerpending",
    "save",
    "location",
    "locationmany",
    "locationnever",
    "accounts",
    "accountsdrawer",
    "rowmenu",
    "rowmenuoff",
    "rowmenumuted",
    "mutemenu",
    "muteuntil",
    "chatmenu",
    "chatmenuoff",
    "searchresults",
    "searchtab",
    "searchchat",
    "searchindexing",
    "emojipicker",
    "emojisearch",
    "hoverpins",
    "model3d",
    "model3dviewer",
    "select",
    "exportdialog",
    "exportdone",
    "forward",
    "forwardcard",
    "split",
    "splitnarrow",
    "splitpick",
    "tabs",
    "grid",
    "sideright",
    "settingstab",
    "persontab",
];

/// Registers the `image://kourier` and `image://kourierart` providers on `engine` (before it
/// loads QML; §8.6) and its guard of incubations ([`guard_incubation`]). [`run`] does it;
/// tests that create their own engine call it too.
pub fn install_image_provider(mut engine: std::pin::Pin<&mut QQmlApplicationEngine>) {
    guard_incubation(engine.as_mut());
    bridge::qobject::install_art_provider(engine.as_mut());
    bridge::qobject::install_image_provider(engine, media::read);
}

/// Makes every deferred deletion of the process (`deleteLater`, QML's `destroy()`, a delegate a
/// view lets go) wait until `engine` has finished its pending incubations: Kirigami's toolbar
/// buttons make their menus by an incubation that nothing cancels when the button goes, and one
/// that ran after its button was deleted crashed the app (`cpp/incubation.h`).
/// [`install_image_provider`] does it; a test that builds an engine without the providers calls
/// it alone.
pub fn guard_incubation(engine: std::pin::Pin<&mut QQmlApplicationEngine>) {
    bridge::qobject::finish_incubation_before_deletes(engine);
}

/// How the UI starts (from the command line, §8.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiOptions {
    /// Without a [`UiContext`]: show the built-in fixture data set instead of nothing.
    pub fixture: bool,
    /// Start on this page (one of [`PAGES`]).
    pub page: Option<String>,
    /// Save a screenshot of the window here and quit.
    pub screenshot: Option<PathBuf>,
    /// Initial window size in pixels.
    pub size: Option<(u32, u32)>,
    /// Debug builds: serve the development control channel on stdin/stdout (`--dev-control`,
    /// [`dev`]).
    #[cfg(debug_assertions)]
    pub dev_control: bool,
    /// Measuring builds (cargo feature `perf`): the scripted session `perf/PerfDriver.qml`
    /// runs (`startup`, `session[:<idle seconds>]`, `notify`; `cargo xtask perf`).
    #[cfg(feature = "perf")]
    pub perf_scenario: Option<String>,
    /// TEST ONLY: a fixture run that behaves as a normal start for the restore of the open
    /// chats: the App writes this text as the preference `layout` (the saved form of
    /// `kourier_viewmodel::layout`, `Layout::to_saved`) into the fixture's own preferences first
    /// and reads it back as a real start does. In the text `ROW<n>` stands for the id of the
    /// chat at row n of the list (inbox, newest first), so a test names chats before the core
    /// has ids. A real run never sets it (the binary builds its options without it).
    pub restore_seed: Option<String>,
}

/// What `App` needs from the running app: commands, events and facts (§8.1).
#[derive(Clone, Debug)]
pub struct UiContext {
    /// The app.
    pub app: AppHandle,
}

static OPTIONS: OnceLock<UiOptions> = OnceLock::new();
static CONTEXT: Mutex<Option<UiContext>> = Mutex::new(None);

/// The options [`run`] was started with (defaults before that).
pub fn options() -> UiOptions {
    OPTIONS.get().cloned().unwrap_or_default()
}

/// Sets the options before the QML engine creates `App` (tests that load QML themselves).
/// Returns `false` when options were already set.
pub fn set_options(opts: UiOptions) -> bool {
    OPTIONS.set(opts).is_ok()
}

/// Tests: says that the desktop session is ending (or not), as the session manager's request
/// would; the question on quitting is then not asked.
#[doc(hidden)]
pub fn set_session_ending(ending: bool) {
    bridge::qobject::set_session_ending(ending);
}

/// Hands the running app to the `App` singleton the QML engine creates next.
pub fn set_context(ctx: UiContext) {
    *CONTEXT.lock().unwrap_or_else(PoisonError::into_inner) = Some(ctx);
}

/// Variables Qt reads that Kourier sets before Qt starts, unless the person set them (to any
/// value, the empty one included). Qt's FFmpeg backend otherwise probes every hardware VIDEO
/// device at the first `MediaPlayer` (vdpau, cuda, vaapi, qsv, vulkan: 1.4 s on the GUI thread
/// and 300 MB more on an NVIDIA machine, measured 2026-10-14), and the only player is the voice
/// note's, which plays audio. The empty list means "none" to Qt (the media research of
/// 2026-10-09 wrote `,`, which does the same); both lists are probed, so both names are needed.
/// A later in-app video player takes its device types from a setting instead. The third is
/// [`JS_GC_NOT_INCREMENTAL`].
pub const QT_ENV_DEFAULTS: [(&str, &str); 3] = [
    ("QT_FFMPEG_DECODING_HW_DEVICE_TYPES", ""),
    ("QT_FFMPEG_ENCODING_HW_DEVICE_TYPES", ""),
    JS_GC_NOT_INCREMENTAL,
];

/// The QML engine's JavaScript garbage collector runs in one go, as before Qt 6.8, not in timed
/// steps (Qt's documented switch: a time limit of 0). Qt 6.11.1's incremental collector crashed
/// in `free()` under `QV4::GCStateMachine::transition()` (a posted event on the Qt thread, no
/// Kourier frame in the stack): `qml_smoke` 4 times in 167 runs under gdb with the incremental
/// collector, 0 in 84 without; glibc's heap checks, `QV4_MM_AGGRESSIVE_GC` and Qt's own
/// cross-check of the incremental marking found nothing of ours (2026-11-11,
/// `notes/kourier/tests-and-ci.md`). Plasma has the same crash (KDE bugs 492606 and 514249). The
/// user's answer of 2026-11-11: off in the app and in the tests. The Qt window tests set it too
/// (`tests/support`).
pub const JS_GC_NOT_INCREMENTAL: (&str, &str) = ("QV4_GC_TIMELIMIT", "0");

/// What a run from the AppImage (`kourier_app::appimage`, architecture §14.1) sets on top of
/// [`QT_ENV_DEFAULTS`]: Qt's portal platform theme. The AppImage holds no theme of a desktop
/// ("Portal theme only", the maintainer's choice of 2026-11-18): a KDE or GNOME platform theme
/// of the system is built against the system's Qt and cannot load into the bundled one. The
/// portal theme asks the desktop's portal for its file dialogs and its colour scheme and draws
/// the rest with Qt's own theme of the desktop. A theme the person set (`qt6ct`, `kde`, the
/// empty value) stays theirs; one that is not in the AppImage makes Qt fall back on its own.
pub const APPIMAGE_ENV_DEFAULTS: [(&str, &str); 1] = [("QT_QPA_PLATFORMTHEME", "xdgdesktopportal")];

/// The defaults of [`QT_ENV_DEFAULTS`], and in a run from the AppImage of
/// [`APPIMAGE_ENV_DEFAULTS`], whose name `is_set` does not know.
pub fn env_defaults(
    is_set: impl Fn(&str) -> bool,
    appimage: bool,
) -> Vec<(&'static str, &'static str)> {
    let extra: &[(&str, &str)] = if appimage {
        &APPIMAGE_ENV_DEFAULTS
    } else {
        &[]
    };
    QT_ENV_DEFAULTS
        .iter()
        .chain(extra)
        .copied()
        .filter(|(name, _)| !is_set(name))
        .collect()
}

/// The names [`prepare_environment`] set (a variable the person set is not among them).
static ENV_SET_BY_KOURIER: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Sets [`QT_ENV_DEFAULTS`] (and [`APPIMAGE_ENV_DEFAULTS`] when this process runs from the
/// AppImage) in the process environment (a variable that is set stays as it is) and remembers
/// which it set, for [`env_set_by_kourier`].
///
/// # Safety
///
/// No other thread may read or write the environment while this runs (`std::env::set_var` is
/// unsafe since edition 2024): call it first in `main`, before the runtime or Qt start a thread.
/// It is the only change Kourier makes to its environment; nothing changes it afterwards.
pub unsafe fn prepare_environment() {
    let mut ours = ENV_SET_BY_KOURIER
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let appimage = kourier_app::appimage::current().is_some();
    for (name, value) in env_defaults(|name| std::env::var_os(name).is_some(), appimage) {
        // SAFETY: the caller's promise above.
        unsafe { std::env::set_var(name, value) };
        ours.push(name);
    }
}

/// The names [`prepare_environment`] set. A program Kourier starts for the person (their
/// browser, the application a file opens in) gets its environment WITHOUT these
/// (`kourier_app::opener`: the child's own copy, the process's is not touched): a player built
/// on Qt Multimedia would decode in software with the empty lists, and a program of the system
/// would look for the AppImage's platform theme in the system's Qt.
pub fn env_set_by_kourier() -> Vec<&'static str> {
    ENV_SET_BY_KOURIER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Takes the context (once, when `App` initializes).
pub(crate) fn take_context() -> Option<UiContext> {
    CONTEXT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

/// Whether this run is the application on a person's desktop: a real profile, no screenshot,
/// no development channel, no measuring session. Only such a run gets the crash reporter; in
/// every other one a crash must not open a dialog.
fn is_normal_run() -> bool {
    let real_profile = CONTEXT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|ctx| !ctx.app.is_fixture());
    let opts = options();
    #[cfg(debug_assertions)]
    let dev_control = opts.dev_control;
    #[cfg(not(debug_assertions))]
    let dev_control = false;
    real_profile
        && !opts.fixture
        && opts.screenshot.is_none()
        && !dev_control
        && !cfg!(feature = "perf")
}

/// Creates the application, loads the QML UI and runs the Qt event loop. Returns the exit code.
pub fn run(opts: UiOptions) -> i32 {
    let _ = set_options(opts);
    qtlog::install();
    // Before anything builds a text: `App` and its models translate while they are created.
    l10n::install();

    // Headless screenshots must show no hover state: park the pointer (also for scripted
    // offscreen runs of the development channel; never on a real display).
    let screenshot = OPTIONS.get().is_some_and(|o| {
        #[cfg(debug_assertions)]
        let scripted =
            o.dev_control && std::env::var_os("QT_QPA_PLATFORM").is_some_and(|p| p == "offscreen");
        #[cfg(not(debug_assertions))]
        let scripted = false;
        o.screenshot.is_some() || scripted
    });
    // QApplication (not QGuiApplication) because the org.kde.desktop style uses QStyle.
    let mut app = QApplication::new();
    kourier_app::trace::mark_with_cpu("startup.qt_app", &[]);
    // The window may hide in the tray or be released while hidden; QML quits explicitly.
    bridge::qobject::set_quit_on_last_window_closed(false);
    // A session that ends closes every window: the question on quitting must not hold it.
    bridge::qobject::watch_session_end();
    if screenshot {
        bridge::qobject::park_cursor();
    }
    // The application's name, version and desktop file name (the Wayland `app_id`) come from
    // its About data; then KDE's defaults for a Kirigami application: the style unless
    // `QT_QUICK_CONTROLS_STYLE` or the platform theme chose one, Breeze icons as the fallback,
    // the desktop's colour scheme. In this order: see `kde::apply_defaults`.
    kde::set_about_data(&kourier_app::about::info(), APP_ID);
    kde::apply_defaults(APP_ID);
    if is_normal_run() {
        kde::start_crash_handler();
    }
    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        l10n::setup_engine(engine.as_mut());
        install_image_provider(engine.as_mut());
        kourier_app::trace::mark_with_cpu("startup.qml_engine", &[]);
        engine.load(&QUrl::from(MAIN_QML));
    }
    kourier_app::trace::mark_with_cpu("startup.qml_loaded", &[]);
    let code = match app.as_mut() {
        Some(app) => app.exec(),
        None => 1,
    };
    // §8.2 step 5: the engine (and with it `App` and the models) goes before the app stops.
    drop(engine);
    media::set_store(None);
    // What Qt says from here on (the application object going, static destructors at exit)
    // is not logged any more: see `qtlog::end`.
    drop(app);
    qtlog::end();
    code
}

#[cfg(test)]
mod qml_rules {
    use std::path::Path;

    fn qml_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("the qml directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                qml_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "qml") {
                out.push(path);
            }
        }
    }

    /// No QML of Kourier uses QtQuick.Shapes: with the threaded render loop Qt's software
    /// renderer of a `Shape` reads the item's window from the render thread and crashed when
    /// rows holding one left the list (`ReceiptIcon.qml`, 2026-10-12).
    #[test]
    fn no_qml_uses_qtquick_shapes() {
        let mut files = Vec::new();
        qml_files(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("qml"),
            &mut files,
        );
        assert!(files.len() > 20, "the QML files were not found");
        let users: Vec<_> = files
            .iter()
            .filter(|f| {
                std::fs::read_to_string(f)
                    .expect("a QML file")
                    .lines()
                    .any(|l| l.trim_start().starts_with("import QtQuick.Shapes"))
            })
            .collect();
        assert!(users.is_empty(), "QtQuick.Shapes is imported by {users:?}");
    }

    /// The chat page takes its models (split view S3a): nothing the chat page makes reads pane 0's
    /// `App.timeline` / `App.composer`, so a second page can have models of its own. Only
    /// `MainWindow.qml` (which hands them to the page) and `ConversationListPage.qml` may.
    #[test]
    fn the_chat_page_reads_no_app_timeline_or_composer() {
        let qml = Path::new(env!("CARGO_MANIFEST_DIR")).join("qml");
        let mut files = Vec::new();
        qml_files(&qml, &mut files);
        assert!(files.len() > 20, "the QML files were not found");
        let listed = [
            "pages/ChatPage.qml",
            "dialogs/AttachmentDeleteDialog.qml",
            "dialogs/ChatDeleteDialog.qml",
            "dialogs/FolderQuestionDialog.qml",
            "dialogs/LocationQuestionDialog.qml",
            "components/DetailsPanel.qml",
            "components/GroupPage.qml",
            "components/PersonPage.qml",
            "components/TimerPart.qml",
        ];
        let mut checked = 0;
        let mut users = Vec::new();
        for f in &files {
            let rel = f
                .strip_prefix(&qml)
                .expect("under qml/")
                .to_string_lossy()
                .replace('\\', "/");
            if !(rel.starts_with("timeline/")
                || rel.starts_with("composer/")
                || listed.contains(&rel.as_str()))
            {
                continue;
            }
            checked += 1;
            let text = std::fs::read_to_string(f).expect("a QML file");
            for (n, line) in text.lines().enumerate() {
                for name in ["App.timeline", "App.composer"] {
                    let mut rest = line;
                    while let Some(at) = rest.find(name) {
                        let after = rest[at + name.len()..].chars().next();
                        if !after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            users.push(format!("{rel}:{}: {}", n + 1, line.trim()));
                        }
                        rest = &rest[at + name.len()..];
                    }
                }
            }
        }
        assert!(
            checked >= listed.len() + 10,
            "only {checked} files were checked"
        );
        assert!(
            users.is_empty(),
            "the chat page's files take `chatModel` / `composerModel`, not App.timeline / App.composer:\n{}",
            users.join("\n")
        );
    }

    /// The 30 s cap of a `--screenshot` run counts from the FIRST start of `shotTimer`
    /// (`MainWindow.qml`): when the start condition flips (a history page that loads more), the
    /// timer starts again but the cap does not, so a page that keeps flipping still ends.
    #[test]
    fn the_screenshot_cap_counts_from_the_first_start_of_its_timer() {
        let text = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("qml/MainWindow.qml"),
        )
        .expect("MainWindow.qml");
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let sets: Vec<usize> = (0..lines.len())
            .filter(|i| lines[*i].starts_with("shotTimer.began = "))
            .collect();
        assert_eq!(sets.len(), 1, "began is set in one place: {sets:?}");
        assert_eq!(
            lines[sets[0] - 1],
            "if (shotTimer.began === 0) {",
            "began is set only at the first start"
        );
        assert!(
            lines.iter().any(|l| l.contains("waited >= 30000")),
            "the cap is still 30 s from began"
        );
    }

    /// A menu item that is hidden is disabled too. The menu's keyboard navigation (Down,
    /// Return) does not skip an item that is only invisible, so a hidden "Transfer History from
    /// Phone…" could be triggered during an import (link feedback L4, review F3). Every
    /// `QQC2.MenuItem` that sets `visible:` of its own, and the `Entry` component of the message
    /// menu (which hides itself by its height), has `enabled: visible`; so has every
    /// `Kirigami.Action` that hides itself (they end up in the toolbar's overflow menu).
    #[test]
    fn a_hidden_menu_item_is_disabled_too() {
        let mut files = Vec::new();
        qml_files(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("qml"),
            &mut files,
        );
        let mut items = 0;
        let mut offenders = Vec::new();
        for file in &files {
            let text = std::fs::read_to_string(file).expect("a QML file");
            let lines: Vec<&str> = text.lines().collect();
            for (start, line) in lines.iter().enumerate() {
                // Also as a property's value or a component: `delegate: QQC2.MenuItem {`,
                // `helpfulAction: Kirigami.Action {`, `component Entry: QQC2.MenuItem {`.
                let head = line.trim();
                let head = head.rsplit_once(": ").map_or(head, |(_, ty)| ty);
                let action = head == "Kirigami.Action {" || head == "QQC2.Action {";
                if !(action || head == "QQC2.MenuItem {") {
                    continue;
                }
                // The item's own properties: the lines at the depth of its opening brace.
                let mut depth = 0i32;
                let (mut hides, mut disables) = (false, false);
                for l in &lines[start..] {
                    let t = l.trim();
                    if depth == 1 {
                        hides |= t.starts_with("visible:") || t.starts_with("height: visible ?");
                        // (An action that has an `enabled:` of its own states when it works; an
                        // item may add its own condition behind `visible &&`.)
                        disables |= t == "enabled: visible"
                            || t.starts_with("enabled: visible && ")
                            || (action && t.starts_with("enabled:"));
                    }
                    depth += i32::try_from(t.matches('{').count()).unwrap_or(0)
                        - i32::try_from(t.matches('}').count()).unwrap_or(0);
                    if depth <= 0 {
                        break;
                    }
                }
                items += 1;
                if hides && !disables {
                    offenders.push(format!("{}:{}", file.display(), start + 1));
                }
            }
        }
        assert!(items > 8, "the menu items were not found ({items})");
        assert!(
            offenders.is_empty(),
            "menu items that hide themselves but stay enabled: {offenders:?}"
        );
    }
}

#[cfg(test)]
mod qt_environment {
    use super::*;

    const DECODING: &str = "QT_FFMPEG_DECODING_HW_DEVICE_TYPES";
    const ENCODING: &str = "QT_FFMPEG_ENCODING_HW_DEVICE_TYPES";
    /// Spelled out, so a typo in `JS_GC_NOT_INCREMENTAL` is caught.
    const GC: &str = "QV4_GC_TIMELIMIT";

    /// Both lists of hardware device types are set empty and the JavaScript collector's time
    /// limit to 0 (not incremental) when nothing set them.
    #[test]
    fn the_defaults_are_set_when_nobody_set_them() {
        assert_eq!(
            env_defaults(|_| false, false),
            vec![(DECODING, ""), (ENCODING, ""), (GC, "0")]
        );
    }

    /// A variable the person set stays theirs, the empty value included: only the others are set.
    #[test]
    fn a_variable_that_is_set_is_left_alone() {
        assert_eq!(
            env_defaults(|name| name == DECODING, false),
            vec![(ENCODING, ""), (GC, "0")]
        );
        assert_eq!(
            env_defaults(|name| name == ENCODING, false),
            vec![(DECODING, ""), (GC, "0")]
        );
        assert_eq!(
            env_defaults(|name| name == GC, false),
            vec![(DECODING, ""), (ENCODING, "")]
        );
        assert!(env_defaults(|_| true, false).is_empty());
        assert!(env_defaults(|_| true, true).is_empty());
    }

    /// A run from the AppImage also takes the portal platform theme, unless the person chose a
    /// theme; any other run leaves the platform theme to Qt.
    #[test]
    fn only_a_run_from_the_appimage_takes_the_portal_theme() {
        const THEME: &str = "QT_QPA_PLATFORMTHEME";
        assert_eq!(
            env_defaults(|_| false, true),
            vec![
                (DECODING, ""),
                (ENCODING, ""),
                (GC, "0"),
                (THEME, "xdgdesktopportal")
            ]
        );
        assert_eq!(
            env_defaults(|name| name == THEME, true),
            vec![(DECODING, ""), (ENCODING, ""), (GC, "0")]
        );
        assert!(
            env_defaults(|_| false, false)
                .iter()
                .all(|(name, _)| *name != THEME)
        );
    }
}
