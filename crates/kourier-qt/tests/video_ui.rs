//! Previews of videos in the real main window: real clips made with the system's ffmpeg, sent
//! through the real core, their still frames in the bubble and in a quote, the moving preview while
//! the pointer rests on one (no item before or after, none for a pointer that only passes), in an
//! album's tile and an All Media square, the viewer's still with its Play button, and the frame of a
//! video waiting in the message field's file list.
//! `KOURIER_VIDEO_UI_SHOTS=<dir>` keeps pictures for a look (in the app's style with
//! `QT_QUICK_CONTROLS_STYLE=org.kde.desktop`, `QT_QPA_PLATFORMTHEME=kde` and a private
//! `XDG_CONFIG_HOME` that has a `kdeglobals`). Without ffmpeg it skips, unless
//! `KOURIER_REQUIRE_FFMPEG` is set. It plays no sound: the clips have none and nothing here plays
//! media.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use cxx_qt_lib::{QByteArray, QQmlApplicationEngine, QUrl};
use cxx_qt_lib_extras::QApplication;
use kourier_app::facade::{RequestId, UiCommand, UiEvent};
use kourier_app::{App, AppHandle, FixtureOptions, Launch, StartOptions};
use kourier_model::{ConversationId, MessageId, Text};
use kourier_qt::{UiContext, UiOptions};

const SCRIPT: &str = r##"
import QtQuick
import QtQml
import app.kourier

MainWindow {
    id: win

    width: 560
    height: 1100
    visible: true

    property string step: "start"
    property int waits: 0
    property int rests: 0
    property real since: 0
    property bool busy: false
    property int grabs: 0
    property var ev: null
    property var tile: null

    readonly property var view: win.chatPage ? win.chatPage.timeline : null

    function fail(msg: string): void {
        console.error("FAIL [" + win.step + "]: " + msg);
        Qt.exit(1);
    }

    function later(what: string): void {
        win.waits += 1;
        if (win.waits > 600) {
            win.fail("never happened: " + what);
        }
    }

    function next(step: string): void {
        win.step = step;
        win.waits = 0;
        win.rests = 0;
    }

    function find(root: Item, pred: var): Item {
        if (pred(root)) {
            return root;
        }
        for (const child of root.children) {
            const hit = win.find(child, pred);
            if (hit) {
                return hit;
            }
        }
        return null;
    }

    function findAll(root: Item, pred: var, out: var): var {
        if (pred(root)) {
            out.push(root);
        }
        for (const child of root.children) {
            win.findAll(child, pred, out);
        }
        return out;
    }

    // The picture blocks of `kind` in the row of `message`.
    function blocks(message: real, kind: string): var {
        const d = win.view.delegateFor(message);
        return d ? win.findAll(d, c => c.mediaAction !== undefined && c.block !== undefined && c.block.kind === kind, []) : [];
    }

    function picture(block: var): var {
        return win.find(block, c => c.objectName === "picture");
    }

    function strips(): var {
        return win.findAll(win.contentItem, c => c.objectName === "videoStrip", []);
    }

    // The one preview there is, once its frames are drawn.
    function playing(): var {
        const all = win.strips();
        if (all.length > 1) {
            win.fail(all.length + " previews at once");
        }
        return all.length === 1 && all[0].ready ? all[0] : null;
    }

    function hover(item: var): void {
        win.ev.mouseMove(item, item.width / 2, item.height / 2, -1, Qt.NoButton, Qt.NoModifier);
    }

    function away(): void {
        win.ev.mouseMove(win.contentItem, 3, 3, -1, Qt.NoButton, Qt.NoModifier);
    }

    function shot(item: var, name: string): void {
        if (SHOTS === "") {
            return;
        }
        win.grabs += 1;
        item.grabToImage(result => {
            result.saveToFile(SHOTS + "/" + name + ".png");
            win.grabs -= 1;
        });
    }

    Timer {
        interval: 40
        repeat: true
        running: true
        onTriggered: {
            if (win.busy || win.grabs > 0) {
                return;
            }
            win.busy = true;
            try {
                win.tick();
            } finally {
                win.busy = false;
            }
        }
    }

    Timer {
        interval: 180000
        running: true
        onTriggered: win.fail("timeout")
    }

    function tick(): void {
        switch (win.step) {
        case "start": {
            if (!win.started || !App.hasAccounts) return win.later("the start page");
            win.ev = Qt.createQmlObject("import QtTest\nTestEvent {}", win.contentItem, "video_ui_events.qml");
            win.openConversation(CONVERSATION);
            win.next("chat");
            return;
        }
        case "chat": {
            if (App.timeline.conversationId !== CONVERSATION || App.timeline.loading) return win.later("the chat");
            const single = win.blocks(SINGLE, "video");
            if (single.length !== 1) return win.later("the video's row");
            const b = single[0];
            if (b.block.url === "" || win.picture(b).status !== Image.Ready) return win.later("the still frame");
            if (Math.abs(b.picW / b.picH - 16 / 9) > 0.03) return win.fail("the frame's shape: " + b.picW + "x" + b.picH);
            if (!win.find(b, c => c.objectName === "badge").visible) return win.fail("no play glyph");
            const reply = win.view.delegateFor(REPLY);
            if (!reply) return win.later("the reply's row");
            const quoted = win.find(reply, c => c.fillMode === Image.PreserveAspectCrop && String(c.source).indexOf("image://kourier/thumb/") === 0);
            if (!quoted || quoted.status !== Image.Ready) return win.later("the frame in the quote");
            if (win.strips().length !== 0) return win.fail("a preview with the pointer nowhere");
            win.shot(win.chatPage, "chat");
            win.next("pass");
            return;
        }
        case "pass": {
            // The pointer only passes over the video.
            win.since = Date.now();
            win.hover(win.blocks(SINGLE, "video")[0]);
            win.next("passOut");
            return;
        }
        case "passOut": {
            win.rests += 1;
            if (win.rests < 3) return;
            const held = Date.now() - win.since;
            win.away();
            if (held >= 300) {
                console.warn("video_ui: the machine was too busy to pass quickly (" + held + " ms)");
                win.next("gone");
                return;
            }
            win.next("passQuiet");
            return;
        }
        case "passQuiet": {
            if (win.strips().length !== 0) return win.fail("a preview for a pointer that only passed");
            win.rests += 1;
            if (win.rests >= 20) win.next("rest");
            return;
        }
        case "gone": {
            if (win.strips().length !== 0) return win.later("the preview to go");
            win.next("rest");
            return;
        }
        case "rest": {
            win.hover(win.blocks(SINGLE, "video")[0]);
            win.next("playing");
            return;
        }
        case "playing": {
            const s = win.playing();
            if (!s) return win.later("the preview");
            const p = win.picture(win.blocks(SINGLE, "video")[0]);
            if (s.parent !== p) return win.fail("the preview is not over the still");
            if (s.width !== p.width || s.height !== p.height) return win.fail("the preview's size: " + s.width + "x" + s.height);
            if (Math.abs(s.frameW / s.frameH - 16 / 9) > 0.03) return win.fail("a frame's shape: " + s.frameW + "x" + s.frameH);
            win.next("cycle");
            return;
        }
        case "cycle": {
            const s = win.playing();
            if (!s) return win.fail("the preview went while the pointer rests");
            if (s.frame < 2) return win.later("the third frame");
            const row = s.children[0].children[0];
            if (!(row.x < -s.width)) return win.fail("the row of frames did not move: " + row.x);
            win.shot(win.chatPage, "hover");
            win.next("leave");
            return;
        }
        case "leave": {
            win.away();
            win.next("left");
            return;
        }
        case "left": {
            if (win.strips().length !== 0) return win.later("the preview to go");
            win.next("album");
            return;
        }
        case "album": {
            const videos = win.blocks(ALBUM, "video");
            if (videos.length !== 1 || videos[0].block.url === "" || win.picture(videos[0]).status !== Image.Ready) return win.later("the album's video tile");
            win.hover(videos[0]);
            win.next("albumPlaying");
            return;
        }
        case "albumPlaying": {
            const s = win.playing();
            if (!s) return win.later("the tile's preview");
            const videos = win.blocks(ALBUM, "video");
            if (s.parent !== win.picture(videos[0])) return win.fail("the preview is not over the tile's still");
            if (Math.abs(s.frameW / s.frameH - 9 / 16) > 0.03) return win.fail("an upright frame's shape: " + s.frameW + "x" + s.frameH);
            win.shot(win.chatPage, "album");
            win.away();
            win.next("albumLeft");
            return;
        }
        case "albumLeft": {
            if (win.strips().length !== 0) return win.later("the tile's preview to go");
            const b = win.blocks(SINGLE, "video")[0];
            win.tile = Qt.createQmlObject("import app.kourier\nMediaTile { attachment: " + b.attachment + "; message: 0; kind: \"video\"; url: \"" + b.block.url + "\"; fullUrl: \"\"; placeholderUrl: \"\"; animated: false; media: true; pixelWidth: 640; pixelHeight: 360; mediaState: \"local\"; progress: 0; sizeLabel: \"0:04\"; width: 120; height: 120; x: 20; y: 120; z: 100 }", win.contentItem, "video_ui_tile.qml");
            win.next("tile");
            return;
        }
        case "tile": {
            const p = win.find(win.tile, c => c.objectName === "mediaPicture");
            if (!p || p.status !== Image.Ready) return win.later("the square's still");
            if (win.strips().length !== 0) return win.fail("a preview in a square the pointer is not on");
            win.hover(win.tile);
            win.next("tilePlaying");
            return;
        }
        case "tilePlaying": {
            const s = win.playing();
            if (!s) return win.later("the square's preview");
            if (!s.crop) return win.fail("a square is cropped");
            const clip = s.children[0];
            const row = clip.children[0];
            if (clip.width !== s.width || clip.height !== s.height) return win.fail("the square is not filled: " + clip.width + "x" + clip.height);
            if (!(row.width / s.frames > s.width + 1)) return win.fail("the frame is not cut at the sides: " + row.width);
            win.shot(win.tile, "square");
            win.away();
            win.next("tileLeft");
            return;
        }
        case "tileLeft": {
            if (win.strips().length !== 0) return win.later("the square's preview to go");
            win.tile.destroy();
            const photo = win.blocks(ALBUM, "image");
            if (photo.length !== 1 || win.picture(photo[0]).status !== Image.Ready) return win.later("the album's photo");
            win.ev.mouseClick(photo[0], photo[0].width / 2, photo[0].height / 2, Qt.LeftButton, Qt.NoModifier, -1);
            win.next("viewer");
            return;
        }
        case "viewer": {
            const v = win.viewerTab.item;
            if (!v || !v.opened) return win.later("the viewer");
            if (v.count !== 2) return win.later("the album in the viewer: " + v.count);
            v.step(1);
            win.next("poster");
            return;
        }
        case "poster": {
            const v = win.viewerTab.item;
            if (!v.video) return win.fail("the second of the album is not the video");
            const still = win.find(v, c => c.objectName === "viewerPoster");
            const play = win.find(v, c => c.objectName === "viewerPlay");
            if (!still.visible || still.status !== Image.Ready) return win.later("the video's still in the viewer");
            if (!play.visible) return win.fail("no Play button");
            // An album opens the viewer with what a single picture does.
            if (!v.saveOffered) return win.fail("no Save for the album's video");
            if (v.itemWidth !== 360 || v.itemHeight !== 640) return win.fail("the video's size: " + v.itemWidth + "x" + v.itemHeight);
            win.rests += 1;
            if (win.rests < 10) return;
            win.shot(v, "viewer");
            win.next("list");
            return;
        }
        case "list": {
            if (win.viewerTab.item) {
                win.viewerTab.item.close();
                return win.later("the viewer closes");
            }
            if (App.composer.addFiles([CLIP_URL, BROKEN_URL]) !== 2) return win.fail("two files are added");
            win.next("listed");
            return;
        }
        case "listed": {
            const rows = win.findAll(win.contentItem, c => c.stage !== undefined && c.canOriginal !== undefined, []);
            if (rows.length !== 2) return win.later("two rows: " + rows.length);
            rows.sort((a, b) => a.index - b.index);
            const frames = rows.map(r => win.find(r, c => c.status !== undefined && String(c.source).startsWith("image://kourier/clip/")));
            if (!frames[0] || !frames[1] || frames[0].status !== Image.Ready || frames[1].status !== Image.Ready) return win.later("the frames in the list");
            if (!frames[0].visible || !win.find(rows[0], c => c.objectName === "clipBadge")) return win.fail("the clip's row shows no frame");
            if (frames[1].visible || win.find(rows[1], c => c.objectName === "clipBadge")) return win.fail("a file that is no video shows a frame");
            win.rests += 1;
            if (win.rests < 10) return;
            win.shot(win.chatPage, "list");
            win.next("done");
            return;
        }
        case "done": {
            Qt.exit(0);
        }
        }
    }
}
"##;

/// A clip of `size` made by the system's ffmpeg (a test picture that moves, no sound).
fn clip(dir: &Path, name: &str, size: &str) -> PathBuf {
    let path = dir.join(name);
    let made = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i"])
        .arg(format!("testsrc2=size={size}:rate=25:duration=4"))
        .args(["-c:v", "libx264", "-preset", "ultrafast"])
        .args(["-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .expect("ffmpeg starts")
        .success();
    assert!(made, "ffmpeg made {name}");
    path
}

/// `path` (a temporary one, nothing to escape) as the text of a QML string.
fn file_url(path: &Path) -> String {
    format!("{:?}", format!("file://{}", path.display()))
}

/// Waits for the core's event that answers `want`.
#[allow(clippy::disallowed_methods)] // The test's main thread, not the Qt thread.
fn answer(app: &AppHandle, command: UiCommand, want: RequestId) -> Vec<MessageId> {
    let mut events = app.subscribe();
    app.send(command).expect("send");
    app.runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(120), async {
            loop {
                match events.recv().await {
                    Ok(UiEvent::FilesStored {
                        request, messages, ..
                    }) if request == want => return messages,
                    Ok(UiEvent::ActionFailed {
                        action: "SendFiles",
                        ..
                    }) => panic!("the core refused the files"),
                    Ok(_) => {}
                    Err(e) => panic!("events: {e}"),
                }
            }
        })
        .await
        .expect("the files were stored in time")
    })
}

/// Sends `paths` into `conv` as one message and returns it.
fn send(app: &AppHandle, conv: ConversationId, request: u64, paths: Vec<PathBuf>) -> MessageId {
    let command = UiCommand::SendFiles {
        conv,
        request: RequestId(request),
        paths: paths.into(),
        as_file: Vec::new(),
        with_location: Vec::new(),
        caption: None,
        reply_to: None,
    };
    let messages = answer(app, command, RequestId(request));
    assert_eq!(messages.len(), 1, "one message");
    messages[0]
}

/// The newest message of `conv` once it is not `before`.
#[allow(clippy::disallowed_methods)] // The test's main thread before Qt runs.
fn newest_after(app: &AppHandle, conv: ConversationId, before: MessageId) -> MessageId {
    use kourier_app::facade::{Query, QueryData, TimelineAnchor, TimelineQuery};
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let query = Query::Timeline(TimelineQuery {
            conv,
            anchor: TimelineAnchor::Newest,
            limit: 4,
        });
        if let Ok(QueryData::Timeline(page)) = app.runtime().block_on(app.query(query))
            && let Some(row) = page.rows.iter().max_by_key(|r| r.id.0)
            && row.id.0 > before.0
        {
            return row.id;
        }
        assert!(std::time::Instant::now() < deadline, "the reply never came");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn main() {
    support::answer_list("video_ui");
    // This test shows a window: always offscreen, whatever the session's platform is.
    // SAFETY: single-threaded test binary, before the app and Qt start.
    unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    // SAFETY: as above.
    unsafe { std::env::set_var("QT_FORCE_STDERR_LOGGING", "1") };
    // SAFETY: as above.
    unsafe { std::env::set_var("LANGUAGE", "en") };
    let ffmpeg = Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ffmpeg {
        assert!(
            std::env::var_os("KOURIER_REQUIRE_FFMPEG").is_none(),
            "ffmpeg is required here"
        );
        println!("video_ui: skipped, no ffmpeg\n\ntest result: ok. 1 passed; 0 failed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("kourier-video-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let wide = clip(&dir, "wide.mp4", "640x360");
    let upright = clip(&dir, "upright.mp4", "360x640");
    // Two files for the list of what waits to be sent: a video, and one that only says it is.
    clip(&dir, "to-send.mp4", "360x640");
    std::fs::write(dir.join("broken.mp4"), "this is no video").expect("write");

    let app = App::start(StartOptions {
        launch: Launch::Fixture(FixtureOptions {
            messages_per_conversation: 12,
            ..FixtureOptions::default()
        }),
        ..StartOptions::default()
    })
    .expect("start the app");
    let handle = app.handle();
    let conv = handle
        .fixture()
        .and_then(|f| f.media_conversation)
        .expect("a media conversation");
    cxx_qt::init_crate!(kourier_qt);
    kourier_qt::set_context(UiContext {
        app: handle.clone(),
    });
    kourier_qt::set_options(UiOptions::default());
    // Nothing here opens a video, and nothing may start a program if a step goes astray.
    kourier_qt::app::set_url_launcher(|_| true);
    // (QApplication, as the app: the pictures can be taken in its `org.kde.desktop` style.)
    let mut qt = QApplication::new();
    let photo = dir.join("photo.png");
    std::fs::write(
        &photo,
        kourier_qt::bridge::qobject::sample_png(320, 200, 100),
    )
    .expect("write the picture");

    let single = send(&handle, conv, 11, vec![wide]);
    let album = send(&handle, conv, 12, vec![photo, upright]);
    handle
        .send(UiCommand::SendText {
            conv,
            text: Text::plain("About that clip"),
            reply_to: Some(single),
        })
        .expect("send the reply");
    let reply = newest_after(&handle, conv, album);

    let shots = std::env::var("KOURIER_VIDEO_UI_SHOTS").unwrap_or_default();
    if !shots.is_empty() {
        std::fs::create_dir_all(&shots).expect("the shots directory");
    }
    let script = SCRIPT
        .replace("CLIP_URL", &file_url(&dir.join("to-send.mp4")))
        .replace("BROKEN_URL", &file_url(&dir.join("broken.mp4")))
        .replace("CONVERSATION", &conv.0.to_string())
        .replace("SINGLE", &single.0.to_string())
        .replace("ALBUM", &album.0.to_string())
        .replace("REPLY", &reply.0.to_string())
        .replace("SHOTS", &format!("{shots:?}"));
    let mut engine = QQmlApplicationEngine::new();
    kourier_qt::bridge::qobject::log_image_requests(true);
    if let Some(mut engine) = engine.as_mut() {
        kourier_qt::install_image_provider(engine.as_mut());
        engine.load_data(
            &QByteArray::from(script.as_str()),
            &QUrl::from("qrc:/qt/qml/app/kourier/qml/video_ui_test.qml"),
        );
    }
    let code = qt.as_mut().map_or(1, |q| q.exec());
    let requests = kourier_qt::bridge::qobject::take_image_request_log();
    kourier_qt::bridge::qobject::log_image_requests(false);
    drop(engine);
    kourier_qt::media::set_store(None);
    app.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
    if code != 0 {
        println!(
            "test previews of videos ... FAILED (exit {code})\n\ntest result: FAILED. 0 passed; 1 failed"
        );
        std::process::exit(1);
    }
    // A preview is asked for only where the pointer rested: two videos, the second look at the
    // first one served from Qt's cache (or asked once more).
    let strips: Vec<&String> = requests
        .iter()
        .filter(|r| r.starts_with("strip/"))
        .collect();
    assert!(
        (2..=3).contains(&strips.len()),
        "previews asked: {strips:?}"
    );
    println!("test previews of videos ... ok\n\ntest result: ok. 1 passed; 0 failed");
}
