//! The groups through `App.layout` (the old split view's `layout_ui`, mapped): two chats open side by
//! side on the real core over the fake network. The groups' models are `App.paneTimeline(slot)` /
//! `App.paneComposer(slot)`; `App.timeline` / `App.composer` follow the FOCUSED group. Opening to the
//! side, paging one pane, focusing, the same chat never in two tabs, closing either group (the files
//! parked for a chat follow it, and a group keeps its slot). Offscreen, silent, `harness = false`.

mod support;

use std::time::Duration;

use cxx_qt_lib::{QByteArray, QGuiApplication, QQmlApplicationEngine, QUrl};
use kourier_app::{App, FixtureOptions, Launch, StartOptions};
use kourier_qt::{UiContext, UiOptions};

const SCRIPT: &str = r#"
import QtQuick
import QtQml
import app.kourier

Item {
    id: test

    property string step: "start"
    property real group: 0
    property real direct: 0
    property real listChangedAt: 0
    property int mainCount: 0
    property int sideCount: 0
    property int timelineSignals: 0

    // The id of the group in pool slot `slot`, 0 for none.
    function groupOfSlot(slot: int): int {
        for (let i = 0; i < groups.count; ++i) {
            const g = groups.objectAt(i);
            if (g && g.slot === slot) return g.groupId;
        }
        return 0;
    }

    function fail(msg: string): void {
        console.error("FAIL [" + step + "]: " + msg);
        Qt.exit(1);
    }

    function arrived(): bool {
        for (let i = 0; i < convs.count; ++i) {
            const c = convs.objectAt(i);
            if (c && c.title === "Wren Tallow" && c.preview === "Message for a newer version") {
                return true;
            }
        }
        return false;
    }

    function ready(model: var, id: real): bool {
        return model.conversationId === id && !model.loading && model.count > 0;
    }

    Instantiator {
        id: groups
        model: App.layout.groups
        delegate: QtObject {
            required property int groupId
            required property int slot
            required property bool focused
        }
    }

    Connections {
        target: App
        function onTimelineChanged(): void { test.timelineSignals += 1; }
    }

    Instantiator {
        id: convs
        model: App.conversations
        delegate: QtObject {
            required property real conversationId
            required property bool isGroup
            required property string title
            required property string preview
        }
    }

    Connections {
        target: App.conversations
        function onDataChanged(): void { test.listChangedAt = Date.now(); }
        function onRowsInserted(): void { test.listChangedAt = Date.now(); }
        function onRowsMoved(): void { test.listChangedAt = Date.now(); }
    }

    Timer {
        interval: 20
        repeat: true
        running: true
        onTriggered: {
            switch (test.step) {
            case "start":
                if (!App.loaded) return;
                App.ready();
                App.login.start("Fake");
                test.step = "input";
                return;
            case "input":
                if (App.login.kind === "failed") return fail(App.login.error);
                if (App.login.kind !== "input") return;
                App.login.submit();
                test.step = "qr";
                return;
            case "qr":
                if (App.login.kind === "failed") return fail(App.login.error);
                if (App.login.kind !== "done") return;
                test.step = "list";
                return;
            case "list":
                if (!App.hasAccounts || convs.count < 15) return;
                if (!test.arrived()) return;
                if (Date.now() - test.listChangedAt < 1500) return;
                for (let i = 0; i < convs.count; ++i) {
                    const c = convs.objectAt(i);
                    if (c.isGroup && test.group === 0) test.group = c.conversationId;
                    else if (!c.isGroup && test.direct === 0) test.direct = c.conversationId;
                }
                if (test.group === 0 || test.direct === 0) return fail("a group and a direct chat");
                if (App.layout.groupCount !== 1) return fail("one group at the start");
                if (App.paneTimeline(1).conversationId !== 0) return fail("pane 1 empty at the start");
                App.openConversation(test.direct);
                test.step = "openA";
                return;
            case "openA":
                if (!test.ready(App.timeline, test.direct)) return;
                if (!App.layout.hasTab(test.direct) || App.layout.hasTab(test.group)) return fail("hasTab with one group");
                if (App.timeline !== App.paneTimeline(0)) return fail("one group: App.timeline is slot 0's");
                if (App.composer.addFiles(["@F1@"]) !== 1) return fail("a file added to pane 0's composer");
                test.step = "filesA";
                return;
            case "filesA":
                if (App.composer.attachmentCount !== 1) return;
                test.timelineSignals = 0;
                App.layout.openChat(test.group, false, "beside");
                // Synchronous: the models are set up in the call.
                if (App.layout.groupCount !== 2) return fail("two groups");
                if (test.groupOfSlot(1) === 0 || test.groupOfSlot(0) === 0) return fail("the new group is slot 1, the old one keeps slot 0");
                if (App.layout.focusedGroup !== test.groupOfSlot(1)) return fail("the new group is focused, got " + App.layout.focusedGroup);
                if (App.paneTimeline(1).conversationId !== test.group) return fail("slot 1 shows the group");
                if (App.paneTimeline(0).conversationId !== test.direct) return fail("slot 0 still shows the direct chat");
                if (App.timeline !== App.paneTimeline(1) || App.composer !== App.paneComposer(1)) return fail("App.timeline follows the focused group");
                if (test.timelineSignals !== 1) return fail("one timelineChanged, got " + test.timelineSignals);
                test.step = "split";
                return;
            case "split":
                if (!test.ready(App.paneTimeline(1), test.group)) return;
                if (App.paneTimeline(0).conversationId !== test.direct || App.paneTimeline(0).count === 0) return fail("pane 0 keeps its rows");
                if (App.paneComposer(0).attachmentCount !== 1) return fail("pane 0's files stay, got " + App.paneComposer(0).attachmentCount);
                if (App.paneComposer(1).attachmentCount !== 0) return fail("pane 1's composer starts empty");
                if (App.paneComposer(1).addFiles(["@F2@", "@F3@"]) !== 2) return fail("two files added to pane 1's composer");
                test.step = "filesB";
                return;
            case "filesB":
                if (App.paneComposer(1).attachmentCount !== 2) return;
                if (App.paneComposer(0).attachmentCount !== 1) return fail("pane 0's files unchanged by pane 1's");
                if (!App.paneTimeline(1).hasOlder) return fail("older rows in the group");
                test.mainCount = App.paneTimeline(0).count;
                test.sideCount = App.paneTimeline(1).count;
                App.fetchOlderIn(1);
                test.step = "paging";
                return;
            case "paging":
                if (App.paneTimeline(1).count <= test.sideCount) return;
                if (App.paneTimeline(1).loading) return;
                if (App.paneTimeline(0).count !== test.mainCount) return fail("pane 0's rows are unchanged by pane 1's paging");
                if (App.paneTimeline(0).conversationId !== test.direct) return fail("pane 0 chat");
                App.layout.focus(test.groupOfSlot(0));
                if (App.layout.focusedGroup !== test.groupOfSlot(0) || App.layout.groupCount !== 2) return fail("group 0 focused");
                if (App.timeline !== App.paneTimeline(0)) return fail("App.timeline follows the focus back");
                if (App.paneTimeline(0).conversationId !== test.direct || App.paneTimeline(1).conversationId !== test.group) return fail("each model keeps its chat");
                if (App.paneComposer(0).attachmentCount !== 1 || App.paneComposer(1).attachmentCount !== 2) return fail("each composer keeps its files");
                test.step = "again";
                return;
            case "again":
                // The group is pane 1's: opening it reveals its tab and focuses its group, no chat in two tabs.
                App.openConversation(test.group);
                if (App.layout.focusedGroup !== test.groupOfSlot(1)) return fail("opening the other group's chat focuses it, got " + App.layout.focusedGroup);
                if (App.paneTimeline(0).conversationId !== test.direct || App.paneTimeline(1).conversationId !== test.group) return fail("no chat moved");
                if (App.layout.groupCount !== 2 || !App.layout.hasTab(test.group) || !App.layout.hasTab(test.direct)) return fail("still two tabs");
                App.layout.focus(test.groupOfSlot(0));
                test.step = "closeSide";
                return;
            case "closeSide":
                App.layout.close(App.layout.tabOfChat(test.group));
                if (App.layout.groupCount !== 1) return fail("closing the group's last tab ends the group");
                if (App.timeline.conversationId !== test.direct) return fail("pane 0 keeps the direct chat");
                if (App.paneTimeline(1).conversationId !== 0) return fail("pane 1 is empty");
                if (App.composer.attachmentCount !== 1) return fail("pane 0's files stay");
                App.layout.openChat(test.group, false, "beside");
                test.step = "resplit";
                return;
            case "resplit":
                if (App.layout.groupCount !== 2 || !test.ready(App.paneTimeline(1), test.group)) return;
                if (App.paneComposer(1).attachmentCount !== 2) return fail("the group's files waited for it, got " + App.paneComposer(1).attachmentCount);
                App.layout.close(App.layout.tabOfChat(test.direct));
                test.step = "closeMain";
                return;
            case "closeMain":
                if (App.layout.groupCount !== 1) return fail("closing group 0 leaves one group");
                if (test.groupOfSlot(1) === 0 || test.groupOfSlot(0) !== 0) return fail("the survivor keeps slot 1");
                if (!test.ready(App.timeline, test.group)) return;
                if (App.timeline !== App.paneTimeline(1)) return fail("App.timeline follows the survivor's slot");
                if (App.paneTimeline(0).conversationId !== 0) return fail("pane 0 is empty");
                if (App.composer.attachmentCount !== 2) return fail("the group's files stay with it, got " + App.composer.attachmentCount);
                if (App.paneComposer(0).attachmentCount !== 0) return fail("pane 0's composer is empty");
                console.warn("PASS");
                Qt.exit(0);
                return;
            }
        }
    }

    Timer {
        interval: 90000
        running: true
        onTriggered: fail("timeout; focused " + App.timeline.conversationId + "/" + App.timeline.count + ", slot 0 " + App.paneTimeline(0).conversationId + ", slot 1 " + App.paneTimeline(1).conversationId + ", groups " + App.layout.groupCount)
    }
}
"#;

fn main() {
    support::answer_list("layout_ui");
    if std::env::var_os("QT_QPA_PLATFORM").is_none() {
        // SAFETY: single-threaded test binary, before the app and Qt start.
        unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    }
    // What the script says when it fails must reach the test's output: without a terminal
    // Qt writes its messages to the journal, and a failure under load left no reason behind.
    // SAFETY: as above.
    unsafe { std::env::set_var("QT_FORCE_STDERR_LOGGING", "1") };
    // Three small files for the composers' strips.
    let dir = std::env::temp_dir().join(format!("kourier-layout-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory for the files");
    let urls: Vec<String> = ["one.txt", "two.txt", "three.txt"]
        .iter()
        .map(|name| {
            let path = dir.join(name);
            std::fs::write(&path, name).expect("write a file");
            path.display().to_string()
        })
        .collect();
    let script = SCRIPT
        .replace("@F1@", &urls[0])
        .replace("@F2@", &urls[1])
        .replace("@F3@", &urls[2]);
    let app = App::start(StartOptions {
        launch: Launch::Fixture(FixtureOptions {
            link: true,
            qr_valid_for: Duration::from_millis(300),
            qr_codes: 3,
            messages_per_conversation: 120,
            ..FixtureOptions::default()
        }),
        ..StartOptions::default()
    })
    .expect("start the app");
    cxx_qt::init_crate!(kourier_qt);
    kourier_qt::set_context(UiContext { app: app.handle() });
    kourier_qt::set_options(UiOptions::default());
    let mut qt = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        kourier_qt::guard_incubation(engine.as_mut());
        engine.load_data(
            &QByteArray::from(script.as_str()),
            &QUrl::from("qrc:/kourier-tests/layout_ui.qml"),
        );
    }
    let code = qt.as_mut().map_or(3, |qt| qt.exec());
    drop(engine);
    app.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
    if code == 0 {
        println!("the groups on the real core ... ok\n\ntest result: ok. 1 passed; 0 failed");
    } else {
        println!(
            "the groups on the real core ... FAILED (exit {code})\n\ntest result: FAILED. 0 passed; 1 failed"
        );
        std::process::exit(1);
    }
}
