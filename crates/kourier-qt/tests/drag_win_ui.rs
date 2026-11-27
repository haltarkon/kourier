//! Drag and drop of tabs and list rows in the real main window (L5): list | workbench over the real core on the
//! fake network, offscreen, `harness = false`, real mouse and key events (`TestEvent`), one child process per case:
//!
//! - `reorder`: one group with three tabs (the last a preview); a real drag of the first tab to after the last: the
//!   order changes, the insertion mark showed during the drag (at the last tab's end), nothing changed before the
//!   release; the dragged preview tab is pinned after its drop; in a mirrored window the row's own order counts;
//! - `between`: two groups of two tabs; a drag of a tab onto the other group's tab row at index 0 moves it there and
//!   focuses that group; dragging a group's last tab out drops that group;
//! - `edges`: one group with three tabs; the second tab onto the right zone: two groups side by side, the shade covers
//!   the right half; the third onto the bottom zone of the right group: three groups, the saved layout equals the one
//!   built by calls; in a mirrored window the pointer's own sides count (the shade follows the pointer's side; the edge the layout gets is the model's other one, `layout_win_ui` `rtl`);
//! - `noops`: the only tab of a group dropped onto its own group's four edges, its middle and its own place on the
//!   row, and outside every target: the saved layout is unchanged and the preview stays a preview; Escape during a
//!   drag: unchanged, no indicator left, the release drops nothing;
//! - `rows`: a list row dragged onto the middle of a group opens that chat there pinned; onto an edge, a new group; a
//!   row of a chat that has a tab moves that tab (the middle, an edge); a click without moving is still a click
//!   (a preview in the focused group); the same drag from a rail row; a row of a chat without a tab dropped between
//!   the first two tabs opens it there, where the mark stood, pinned;
//! - `forward3`: three groups; a message dragged from the first onto the third stages the forward card there, its
//!   composer has the keyboard, no split indicator showed, the layout is unchanged;
//! - `narrow`: in the narrow form a press and move on a tab starts no drag (the layout is unchanged), a click works.
//!
//! `KOURIER_DRAG_WIN_ONLY=a,b` picks cases. The parent fails on a script error.

mod support;

use std::process::Command;

use cxx_qt_lib::{QByteArray, QGuiApplication, QQmlApplicationEngine, QUrl};
use kourier_app::{App, FixtureOptions, Launch, StartOptions};
use kourier_model::ConversationId;
use kourier_qt::{UiContext, UiOptions};
use kourier_viewmodel::layout::{At, Edge4, How, Layout, TabKind};

const SCRIPT: &str = r##"
import QtQuick
import QtQml
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import app.kourier

MainWindow {
    id: win

    width: 1500
    height: 800
    visible: true

    readonly property string kase: "DRAG_CASE"
    readonly property real timerConv: TIMER_CONV
    readonly property string expectEdges: "EXPECT_EDGES"
    property string step: "start"
    property int waits: 0
    property var ev: null
    property var ids: []
    property bool busy: false
    property var dgFrom: null
    property var dgTo: null
    property string dgOver: ""
    property string save0: ""
    property int ti: 0
    property var targets: []
    property real tabId0: 0
    property real taken0: 0
    property real takenBase: 0
    property var pressed: null
    // Frames drawn (`frameSwapped`): the narrow case clicks a tab only once the narrow form has been drawn twice.
    property int frames: 0
    property int nrFrames: 0
    property var nrAt: null
    // The mirrored reorder (`ro-rtl`): the frame count when the row was mirrored, the tabs' places at the tick before.
    property int roFrames: 0
    property string roAt: ""

    onClosedForGood: {}
    onFrameSwapped: win.frames += 1

    function fail(msg: string): void {
        console.error("FAIL [" + step + "]: " + msg);
        Qt.exit(1);
    }
    function later(what: string): void {
        win.waits += 1;
        if (win.waits > 1500) {
            fail("never happened: " + what);
        }
    }
    function next(step: string): void {
        win.step = step;
        win.waits = 0;
    }
    function done(): void {
        console.warn("PASS");
        Qt.exit(0);
    }
    function key(k: int): void {
        if (!win.ev.keyClick(k, Qt.NoModifier, -1)) win.fail("the key event was not delivered");
    }
    function click(item: Item, x: real, y: real): void {
        if (!win.ev.mouseClick(item, x, y, Qt.LeftButton, Qt.NoModifier, -1)) win.fail("the mouse event was not delivered");
    }
    function find(root: Item, pred: var): Item {
        if (pred(root)) return root;
        for (const child of root.children) {
            const hit = win.find(child, pred);
            if (hit) return hit;
        }
        return null;
    }
    function gu(n: real): real {
        return Kirigami.Units.gridUnit * n;
    }
    function area(page: Item): Item {
        return page.composer?.textArea ?? null;
    }
    function views(): var {
        const out = [];
        if (win.workbench === null) return out;
        const g = win.workbench.groups;
        for (let i = 0; i < g.count; ++i) {
            const v = g.itemAt(i);
            if (v !== null) out.push(v);
        }
        return out;
    }
    function tabs(view: Item): var {
        const out = [];
        for (let i = 0; i < view.tabButtons.count; ++i) {
            const t = view.tabButtons.itemAt(i);
            if (t !== null) out.push(t);
        }
        return out.length === view.tabsModel.rowCount() ? out : [];
    }
    function convs(view: Item): var {
        return win.tabs(view).map(t => t.model.conversationId);
    }
    function tabFor(view: Item, conv: real): Item {
        for (const t of win.tabs(view)) {
            if (t.model.conversationId === conv) return t;
        }
        return null;
    }
    function ready(n: int): bool {
        const vs = win.views();
        if (vs.length !== n || n === 0) return false;
        for (const v of vs) {
            const p = v.page;
            if (!p.open || p.chatModel.count <= 0 || p.chatModel.loading || p.timeline.rowList.count <= 0 || win.area(p) === null) return false;
            if (win.tabs(v).length === 0) return false;
        }
        return true;
    }
    function same(a: var, b: var): bool {
        return JSON.stringify(a) === JSON.stringify(b);
    }
    function begin(): bool {
        if (!win.started || !App.hasAccounts || App.conversationAt(7) === 0) return false;
        win.ev = Qt.createQmlObject("import QtTest\nTestEvent {}", win.contentItem, "drag_win_ui_events.qml");
        const ids = [];
        for (let i = 0; i < 8 && ids.length < 6; ++i) {
            const id = App.conversationAt(i);
            if (id !== win.timerConv) ids.push(id);
        }
        win.ids = ids;
        return true;
    }
    // The layout as stored: a save is asked for first (a drag's end writes it).
    function saved(): string {
        App.layout.endDrag();
        return App.layout.savedText();
    }
    function lp(): Item {
        return win.pageStack.get(0);
    }
    function focusedView(): Item {
        for (const v of win.views()) {
            if (v.focused) return v;
        }
        return null;
    }
    function id(n: int): real {
        return win.ids[n];
    }

    // ---- the drag ----
    function pt(item: Item, x: real, y: real): point {
        return item.mapToItem(win.contentItem, x, y);
    }
    // The tab scrolled into the row's view (the tabs keep their own widths since L6a: a narrow row scrolls).
    function inView(view: Item, index: int): Item {
        view.tabBar.contentItem.positionViewAtIndex(index, ListView.Contain);
        return win.tabs(view)[index];
    }
    function tabPt(t: Item): point {
        return win.pt(t, t.width * 0.3, t.height / 2);
    }
    function carrier(): Item {
        return win.placeDragItem;
    }
    function dgMove(at: point, buttons: int): void {
        if (!win.ev.mouseMove(win.contentItem, at.x, at.y, -1, buttons, Qt.NoModifier)) win.fail("the mouse move was not delivered");
    }
    function dgPress(at: point): void {
        if (!win.ev.mousePress(win.contentItem, at.x, at.y, Qt.LeftButton, Qt.NoModifier, -1)) win.fail("the mouse press was not delivered");
    }
    function dgRelease(at: point): void {
        if (!win.ev.mouseRelease(win.contentItem, at.x, at.y, Qt.LeftButton, Qt.NoModifier, -1)) win.fail("the mouse release was not delivered");
    }
    function shift(at: point, dx: real, dy: real): point {
        return Qt.point(at.x + dx, at.y + dy);
    }
    // Press at `from`, a move past the start distance; the next tick moves to `to` and goes on at step `over`.
    function dgBegin(from: point, to: point, over: string): void {
        win.dgFrom = from;
        win.dgTo = to;
        win.dgOver = over;
        win.taken0 = win.carrier().taken + win.carrier().missed;
        win.dgPress(from);
        win.dgMove(win.shift(from, 4, 0), Qt.LeftButton);
        win.dgMove(win.shift(from, 16, 2), Qt.LeftButton);
        win.next("dg-moved");
    }
    function dgDrop(after: string): void {
        win.dgRelease(win.dgTo);
        win.next(after);
    }
    // The drag has ended (a drop or a miss was counted).
    function dgEnded(): bool {
        const c = win.carrier();
        return !c.dragging && c.taken + c.missed > win.taken0;
    }
    function mark(view: Item): Item {
        return win.find(view, c => c.objectName === "dropMark");
    }
    function shade(view: Item): Item {
        return win.find(view, c => c.objectName === "dropShade");
    }
    function near(a: real, b: real, d: real): bool {
        return Math.abs(a - b) <= d;
    }
    // The shade of `view` covers exactly `x, y, w, h` (fractions of the view).
    function shadeProblem(view: Item, fx: real, fy: real, fw: real, fh: real): string {
        const s = win.shade(view);
        if (s === null || !s.visible) return "the shade shows";
        const ok = win.near(s.x, view.width * fx, 2) && win.near(s.y, view.height * fy, 2) && win.near(s.width, view.width * fw, 2) && win.near(s.height, view.height * fh, 2);
        return ok ? "" : "the shade is " + [s.x, s.y, s.width, s.height].join(",") + " of " + view.width + "x" + view.height;
    }
    function anyShade(): bool {
        for (const v of win.views()) {
            const s = win.shade(v);
            if (s !== null && s.visible) return true;
            const m = win.mark(v);
            if (m !== null && m.visible) return true;
        }
        return false;
    }
    function rowOf(conv: real): Item {
        return win.rowOfConversation(conv);
    }
    function rowPt(row: Item): point {
        return win.pt(row, row.rail ? row.width / 2 : row.width * 0.3, row.height / 2);
    }
    // A message of `page` where a drag starts: `{ id, at }`; null: none yet.
    function dgPoint(page: Item): var {
        const view = page.timeline;
        const list = view.rowList;
        for (let i = 0; i < list.count; ++i) {
            const d = list.itemAtIndex(i);
            if (d === null || d.dragStartAt === undefined || (d.messageId ?? 0) <= 0) continue;
            const b = win.find(d, c => c.objectName === "bubble");
            if (b === null) continue;
            for (let y = 4; y < b.height - 2; y += 4) {
                for (let x = 4; x < b.width - 2; x += 4) {
                    const p = b.mapToItem(d, x, y);
                    const v = d.mapToItem(view, p.x, p.y);
                    if (v.x < 30 || v.y < 30 || v.x > view.width - 70 || v.y > view.height - 30) continue;
                    if (d.dragStartAt(p)) return { id: d.messageId, at: d.mapToItem(win.contentItem, p.x, p.y) };
                }
            }
        }
        return null;
    }

    Timer {
        interval: 40
        repeat: true
        running: true
        onTriggered: {
            if (win.busy) return;
            win.busy = true;
            try {
                win.tick();
            } finally {
                win.busy = false;
            }
        }
    }

    function tick(): void {
        const vs = win.views();
        const left = vs.length > 0 ? vs[0] : null;
        const right = vs.length > 1 ? vs[1] : null;
        switch (win.step) {
        case "start":
            if (!win.begin()) return win.later("the list");
            win.openConversation(win.kase === "reorder" ? win.id(1) : win.id(0));
            win.next(win.kase + "-1");
            return;

        // ---- the drag's first half, shared ----
        case "dg-moved": {
            const c = win.carrier();
            if (c === null || !c.dragging) return win.later("the drag starts past the start distance");
            const to = win.dgTo;
            win.dgMove(Qt.point((win.dgFrom.x + to.x) / 2, (win.dgFrom.y + to.y) / 2), Qt.LeftButton);
            win.dgMove(to, Qt.LeftButton);
            win.next(win.dgOver);
            return;
        }

        // ---- reorder ----
        case "reorder-1":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.id(1), false, "focused");
            App.layout.openChat(win.id(2), false, "focused");
            App.layout.openChat(win.id(0), true, "focused");
            win.next("ro-2");
            return;
        case "ro-2": {
            if (!win.ready(1) || !win.same(win.convs(left), [win.id(1), win.id(2), win.id(0)])) return win.later("three tabs");
            if (!win.same(win.tabs(left).map(t => t.model.preview), [false, false, true])) return win.fail("the last is a preview");
            const t = win.tabs(left);
            win.dgBegin(win.tabPt(t[0]), win.pt(t[2], t[2].width + 8, t[2].height / 2), "ro-over1");
            return;
        }
        case "ro-over1": {
            const t = win.tabs(left);
            const m = win.mark(left);
            if (m === null || !m.visible) return win.later("the insertion mark shows");
            if (win.carrier().kind !== "tab" || win.carrier().Drag.keys[0] !== "application/x-kourier-tab") return win.fail("a tab is carried under its own key");
            if (!win.near(win.pt(m, m.width / 2, 0).x, win.pt(t[2], t[2].width, 0).x, 4)) {
                // (The mark follows the pointer: a tab that was resized after the hover gets it right on the next move.)
                win.dgMove(win.shift(win.dgTo, win.waits % 2, 0), Qt.LeftButton);
                if (win.waits > 100) return win.fail("the mark stands at the end of the last tab: " + win.pt(m, m.width / 2, 0).x + " vs " + win.pt(t[2], t[2].width, 0).x);
                return win.later("the mark at the end of the last tab");
            }
            if (win.shade(left).visible) return win.fail("no shade over the tab row");
            if (!win.same(win.convs(left), [win.id(1), win.id(2), win.id(0)])) return win.fail("nothing changes before the release");
            win.dgDrop("ro-d1");
            return;
        }
        case "ro-d1": {
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.same(win.convs(left), [win.id(2), win.id(0), win.id(1)])) return win.later("the order after the drop: " + win.convs(left));
            if (win.mark(left).visible) return win.fail("no mark after the drop");
            if (!win.same(win.tabs(left).map(t => t.model.preview), [false, true, false])) return win.fail("the dragged tab is pinned, the other preview stays");
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            const t = win.tabs(left);
            win.dgBegin(win.tabPt(t[1]), win.pt(t[0], 2, t[0].height / 2), "ro-over2");
            return;
        }
        case "ro-over2": {
            const m = win.mark(left);
            if (m === null || !m.visible) return win.later("the mark");
            win.dgDrop("ro-d2");
            return;
        }
        case "ro-d2":
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.same(win.convs(left), [win.id(0), win.id(2), win.id(1)])) return win.later("the preview tab moved to the front: " + win.convs(left));
            if (!win.same(win.tabs(left).map(t => t.model.preview), [false, false, false])) return win.fail("a dragged preview tab is pinned");
            win.LayoutMirroring.enabled = true;
            win.LayoutMirroring.childrenInherit = true;
            win.roFrames = win.frames;
            win.roAt = "";
            win.next("ro-rtl");
            return;
        case "ro-rtl": {
            const t = win.tabs(left);
            if (t.length !== 3 || !(win.pt(t[0], 0, 0).x > win.pt(t[2], 0, 0).x)) return win.later("the mirrored row");
            // The drag begins once the mirrored row is drawn and at rest: two frames since the mirroring and every tab
            // where it stood, as wide as it was, at the tick before (STRIKE 1, 2026-11-20, under load: a drag begun in
            // the first tick of the mirrored row hovered a point the last tab then left, and the mark stood a tab away).
            const at = t.map(x => win.pt(x, 0, 0).x + "/" + x.width).join(",");
            const was = win.roAt;
            win.roAt = at;
            if (win.frames < win.roFrames + 2 || was !== at) {
                win.update();
                return win.later("the mirrored row drawn and at rest");
            }
            // The row's own order: the end of the row is on the left; the last tab lies at the left end.
            win.dgBegin(win.tabPt(t[0]), win.pt(t[2], 2, t[2].height / 2), "ro-over3");
            return;
        }
        case "ro-over3": {
            const t = win.tabs(left);
            const m = win.mark(left);
            if (m === null || !m.visible) return win.later("the mark");
            if (!win.near(win.pt(m, m.width / 2, 0).x, win.pt(t[2], 0, 0).x, 4)) {
                // As at `ro-over1`: the mark follows the pointer, so the pointer goes again to where the last tab stands now.
                win.dgTo = win.pt(t[2], 2, t[2].height / 2);
                win.dgMove(win.shift(win.dgTo, win.waits % 2, 0), Qt.LeftButton);
                if (win.waits > 100) return win.fail("mirrored: the mark stands at the left end of the last tab: " + win.pt(m, 0, 0).x + " " + win.pt(t[2], 0, 0).x);
                return win.later("mirrored: the mark at the left end of the last tab");
            }
            win.dgDrop("ro-d3");
            return;
        }
        case "ro-d3":
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.same(win.convs(left), [win.id(2), win.id(1), win.id(0)])) return win.later("mirrored: the tab went to the end: " + win.convs(left));
            win.LayoutMirroring.enabled = false;
            return win.done();

        // ---- between ----
        case "between-1":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.id(0), false, "focused");
            App.layout.openChat(win.id(1), false, "focused");
            App.layout.openChat(win.id(2), false, "beside");
            win.next("bt-2");
            return;
        case "bt-2":
            if (!win.ready(2) || App.layout.focusedGroup !== right.groupId) return win.later("two groups");
            App.layout.openChat(win.id(3), false, "focused");
            win.next("bt-3");
            return;
        case "bt-3": {
            if (!win.ready(2) || !win.same(win.convs(left), [win.id(0), win.id(1)]) || !win.same(win.convs(right), [win.id(2), win.id(3)])) return win.later("two tabs in each group");
            const r = win.tabs(right);
            win.dgBegin(win.tabPt(win.tabs(left)[0]), win.pt(r[0], 2, r[0].height / 2), "bt-over1");
            return;
        }
        case "bt-over1": {
            const m = win.mark(right);
            if (m === null || !m.visible) return win.later("the mark in the other group's row");
            if (win.mark(left).visible) return win.fail("only the group under the pointer shows a mark");
            win.dgDrop("bt-d1");
            return;
        }
        case "bt-d1": {
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.same(win.convs(left), [win.id(1)]) || !win.same(win.convs(right), [win.id(0), win.id(2), win.id(3)])) return win.later("the tab moved to index 0 of the other group: " + win.convs(left) + " / " + win.convs(right));
            if (App.layout.focusedGroup !== right.groupId || !win.area(right.page).activeFocus) return win.later("the receiving group has the focus and its composer the keyboard");
            const r = win.tabs(right);
            win.dgBegin(win.tabPt(win.tabs(left)[0]), win.pt(r[2], r[2].width + 8, r[2].height / 2), "bt-over2");
            return;
        }
        case "bt-over2":
            if (!win.mark(right).visible) return win.later("the mark");
            win.dgDrop("bt-d2");
            return;
        case "bt-d2":
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.ready(1)) return win.later("the emptied group is gone");
            if (!win.same(win.convs(win.views()[0]), [win.id(0), win.id(2), win.id(3), win.id(1)])) return win.later("the last tab went to the end: " + win.convs(win.views()[0]));
            return win.done();

        // ---- edges ----
        case "edges-1":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.id(0), false, "focused");
            App.layout.openChat(win.id(1), false, "focused");
            App.layout.openChat(win.id(2), false, "focused");
            win.next("ed-2");
            return;
        case "ed-2": {
            if (!win.ready(1) || win.tabs(left).length !== 3) return win.later("three tabs");
            win.dgBegin(win.tabPt(win.tabs(left)[1]), win.pt(left, left.width * 0.9, left.height * 0.5), "ed-over1");
            return;
        }
        case "ed-over1": {
            const p = win.shadeProblem(left, 0.5, 0, 0.5, 1);
            if (p !== "") return win.later(p);
            if (win.mark(left).visible) return win.fail("no mark on the body");
            win.dgDrop("ed-d1");
            return;
        }
        case "ed-d1":
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.ready(2) || !win.same(win.convs(left), [win.id(0), win.id(2)]) || !win.same(win.convs(right), [win.id(1)])) return win.later("two groups side by side: " + win.convs(left));
            if (!(right.x > left.x) || win.tabs(right)[0].model.preview) return win.fail("the new group is at the right and its tab pinned");
            if (App.layout.focusedGroup !== right.groupId || !win.area(right.page).activeFocus) return win.later("the new group has the focus");
            win.dgBegin(win.tabPt(win.tabs(left)[1]), win.pt(right, right.width * 0.5, right.height * 0.9), "ed-over2");
            return;
        case "ed-over2": {
            const p = win.shadeProblem(right, 0, 0.5, 1, 0.5);
            if (p !== "") return win.later(p);
            win.dgDrop("ed-d2");
            return;
        }
        case "ed-d2": {
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.ready(3)) return win.later("three groups");
            const g = win.views();
            if (!win.same([win.convs(g[0]), win.convs(g[1]), win.convs(g[2])], [[win.id(0)], [win.id(1)], [win.id(2)]])) return win.fail("the grid's chats: " + g.map(v => win.convs(v)).join(" | "));
            if (!(g[0].x < g[1].x && g[1].x === g[2].x && g[1].y < g[2].y)) return win.fail("the grid shape: " + g.map(v => v.x + "," + v.y).join(" "));
            win.next("ed-saved");
            return;
        }
        case "ed-saved": {
            // The save is asked for here and read a tick later (the preference is written by the desktop task).
            if (win.waits === 0) App.layout.endDrag();
            const want = win.expectEdges.replace(/100([1-3])/g, (m, d) => String(win.id(Number(d) - 1)));
            if (App.layout.savedText() !== want) {
                if (win.waits > 100) return win.fail("the saved layout differs from the one built by calls:\n" + App.layout.savedText() + "\n" + want);
                return win.later("the saved layout");
            }
            win.save0 = want;
            win.LayoutMirroring.enabled = true;
            win.LayoutMirroring.childrenInherit = true;
            win.next("ed-rtl");
            return;
        }
        case "ed-rtl": {
            const g = win.views();
            win.dgBegin(win.tabPt(win.tabs(g[2])[0]), win.pt(g[0], g[0].width * 0.9, g[0].height * 0.5), "ed-over3");
            return;
        }
        case "ed-over3": {
            // The zones are the pointer's own sides (the grid is mirrored, a group is not): the pointer's right half is the shade.
            const p = win.shadeProblem(win.views()[0], 0.5, 0, 0.5, 1);
            if (p !== "") return win.later("mirrored: " + p);
            win.key(Qt.Key_Escape);
            win.next("ed-esc");
            return;
        }
        case "ed-esc":
            if (win.carrier().dragging || win.anyShade()) return win.later("Escape ends the drag and clears the indicator");
            win.dgRelease(win.dgTo);
            win.next("ed-end");
            return;
        case "ed-end":
            if (win.saved() !== win.save0) return win.fail("Escape changes nothing");
            win.LayoutMirroring.enabled = false;
            return win.done();

        // ---- noops ----
        case "noops-1": {
            if (!win.ready(1) || win.tabs(left).length !== 1 || !win.tabs(left)[0].model.preview) return win.later("one preview tab");
            App.layout.endDrag();
            win.next("no-0");
            return;
        }
        case "no-0": {
            if (App.layout.savedText() === "") return win.later("the saved layout");
            win.save0 = App.layout.savedText();
            const t = win.tabs(left)[0];
            win.targets = [
                win.pt(left, left.width * 0.92, left.height * 0.5),
                win.pt(left, left.width * 0.5, left.height * 0.92),
                win.pt(left, left.width * 0.08, left.height * 0.5),
                win.pt(left, left.width * 0.5, left.height * 0.28),
                win.pt(left, left.width * 0.5, left.height * 0.5),
                win.pt(t, t.width + 8, t.height / 2),
                win.pt(t, 2, t.height / 2)
            ];
            win.ti = 0;
            win.next("no-loop");
            return;
        }
        case "no-loop":
            if (win.ti >= win.targets.length) {
                win.next("no-esc");
                return;
            }
            win.dgBegin(win.tabPt(win.tabs(left)[0]), win.targets[win.ti], "no-over");
            return;
        case "no-over":
            if (win.ti < 5 && !(win.shade(left).visible)) return win.later("the shade shows for zone " + win.ti);
            if (win.ti >= 5 && !win.mark(left).visible) return win.later("the mark shows");
            win.dgDrop("no-after");
            return;
        case "no-after":
            if (!win.dgEnded()) return win.later("the drop");
            if (win.saved() !== win.save0 || App.layout.groupCount !== 1) return win.fail("zone " + win.ti + " changed the layout");
            if (!win.tabs(left)[0].model.preview) return win.fail("a no-op does not pin");
            win.ti += 1;
            win.next("no-loop");
            return;
        case "no-esc":
            win.takenBase = win.carrier().taken;
            win.dgBegin(win.tabPt(win.tabs(left)[0]), win.targets[0], "no-esc-over");
            return;
        case "no-esc-over":
            if (!win.shade(left).visible) return win.later("the shade");
            win.key(Qt.Key_Escape);
            win.next("no-esc-after");
            return;
        case "no-esc-after":
            if (win.carrier().dragging || win.anyShade()) return win.later("Escape clears the drag and the indicator");
            win.dgRelease(win.dgTo);
            win.next("no-esc-end");
            return;
        case "no-esc-end":
            if (win.saved() !== win.save0 || win.carrier().taken !== win.takenBase) return win.fail("the release after Escape drops nothing");
            win.dgBegin(win.tabPt(win.tabs(left)[0]), win.pt(win.lp(), 60, 300), "no-out");
            return;
        case "no-out":
            if (win.anyShade()) return win.fail("no indicator outside every group");
            win.dgDrop("no-out-after");
            return;
        case "no-out-after":
            if (!win.dgEnded()) return win.later("the drop");
            if (win.saved() !== win.save0 || win.carrier().taken !== win.takenBase) return win.fail("a drop outside every target changes nothing");
            return win.done();

        // ---- rows ----
        case "rows-1": {
            if (!win.ready(1)) return win.later("the first chat");
            const row = win.rowOf(win.id(1));
            if (row === null) return win.later("the row");
            win.dgBegin(win.rowPt(row), win.pt(left, left.width / 2, left.height / 2), "rw-over1");
            return;
        }
        case "rw-over1": {
            const p = win.shadeProblem(left, 0, 0, 1, 1);
            if (p !== "") return win.later(p);
            if (win.carrier().kind !== "chat" || win.carrier().Drag.keys[0] !== "application/x-kourier-chat") return win.fail("a chat is carried under its own key");
            win.dgDrop("rw-d1");
            return;
        }
        case "rw-d1": {
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.same(win.convs(left), [win.id(0), win.id(1)]) || App.layout.groupCount !== 1) return win.later("the chat opened in the group: " + win.convs(left));
            if (win.tabFor(left, win.id(1)).model.preview) return win.fail("pinned");
            const row = win.rowOf(win.id(2));
            if (row === null) return win.later("the row");
            win.dgBegin(win.rowPt(row), win.pt(left, left.width * 0.9, left.height * 0.5), "rw-over2");
            return;
        }
        case "rw-over2": {
            const p = win.shadeProblem(left, 0.5, 0, 0.5, 1);
            if (p !== "") return win.later(p);
            win.dgDrop("rw-d2");
            return;
        }
        case "rw-d2": {
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.ready(2) || !win.same(win.convs(right), [win.id(2)]) || win.tabs(right)[0].model.preview) return win.later("a new group at the right with the chat, pinned");
            win.tabId0 = App.layout.tabOfChat(win.id(0));
            const row = win.rowOf(win.id(0));
            if (row === null) return win.later("the row");
            win.dgBegin(win.rowPt(row), win.pt(right, right.width / 2, right.height / 2), "rw-over3");
            return;
        }
        case "rw-over3":
            if (win.shadeProblem(right, 0, 0, 1, 1) !== "") return win.later("the middle shade");
            win.dgDrop("rw-d3");
            return;
        case "rw-d3": {
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.same(win.convs(left), [win.id(1)]) || !win.same(win.convs(right), [win.id(2), win.id(0)])) return win.later("the chat's tab moved: " + win.convs(left) + " / " + win.convs(right));
            if (App.layout.tabOfChat(win.id(0)) !== win.tabId0) return win.fail("the same tab, not a new one");
            win.tabId0 = App.layout.tabOfChat(win.id(2));
            const row = win.rowOf(win.id(2));
            if (row === null) return win.later("the row");
            win.dgBegin(win.rowPt(row), win.pt(left, left.width * 0.5, left.height * 0.9), "rw-over4");
            return;
        }
        case "rw-over4":
            if (win.shadeProblem(left, 0, 0.5, 1, 0.5) !== "") return win.later("the bottom shade");
            win.dgDrop("rw-d4");
            return;
        case "rw-d4": {
            if (!win.dgEnded()) return win.later("the drop");
            if (!win.ready(3)) return win.later("three groups");
            if (App.layout.tabOfChat(win.id(2)) !== win.tabId0) return win.fail("an edge drop of a chat that has a tab moves that tab");
            const g = win.views();
            if (!win.same(g.map(v => win.convs(v)), [[win.id(1)], [win.id(0)], [win.id(2)]]) && !win.same(g.map(v => win.convs(v)), [[win.id(1)], [win.id(2)], [win.id(0)]])) return win.fail("the groups: " + g.map(v => win.convs(v)).join(" | "));
            const row = win.rowOf(win.id(3));
            if (row === null) return win.later("the row");
            win.click(row, row.width * 0.3, row.height / 2);
            win.next("rw-d5");
            return;
        }
        case "rw-d5": {
            const f = win.focusedView();
            const t = f === null ? null : win.tabFor(f, win.id(3));
            if (t === null || !t.model.preview) return win.later("a click without moving opens a preview in the focused group");
            win.width = Math.round(win.sideWidth + win.gu(52));
            win.next("rw-rail");
            return;
        }
        case "rw-rail": {
            const lp = win.lp();
            if (!lp.rail || Math.abs(lp.width - lp.railWidth) > 1 || !win.ready(3)) return win.later("the rail form");
            const row = win.rowOf(win.id(4));
            if (row === null || !row.rail) return win.later("a rail row");
            const f = win.focusedView();
            win.dgBegin(win.rowPt(row), win.pt(f, f.width / 2, f.height / 2), "rw-over5");
            return;
        }
        case "rw-over5":
            if (win.shadeProblem(win.focusedView(), 0, 0, 1, 1) !== "") return win.later("the middle shade");
            win.dgDrop("rw-d6");
            return;
        case "rw-d6": {
            if (!win.dgEnded()) return win.later("the drop");
            const f = win.focusedView();
            const t = f === null ? null : win.tabFor(f, win.id(4));
            if (t === null || t.model.preview) return win.later("a rail row's chat opens pinned in the group");
            win.next("rw-slot");
            return;
        }
        case "rw-slot": {
            const f = win.focusedView();
            const ts = f === null ? [] : win.tabs(f);
            if (ts.length < 2) return win.later("two tabs in the focused group");
            const row = win.rowOf(win.id(5));
            if (row === null) return win.later("the row");
            if (App.layout.tabOfChat(win.id(5)) !== 0) return win.fail("the sixth chat has a tab already");
            win.pressed = win.convs(f);
            win.dgBegin(win.rowPt(row), win.pt(ts[1], 2, ts[1].height / 2), "rw-over6");
            return;
        }
        case "rw-over6": {
            const m = win.mark(win.focusedView());
            if (m === null || !m.visible) return win.later("the mark between the first two tabs");
            win.dgDrop("rw-d7");
            return;
        }
        case "rw-d7": {
            if (!win.dgEnded()) return win.later("the drop");
            const f = win.focusedView();
            const want = [win.pressed[0], win.id(5)].concat(win.pressed.slice(1));
            if (f === null || !win.same(win.convs(f), want)) return win.later("the chat where the mark stood: " + (f === null ? "" : win.convs(f)));
            if (win.tabFor(f, win.id(5)).model.preview) return win.fail("a row dropped on the tab row opens pinned");
            return win.done();
        }

        // ---- forward3 ----
        case "forward3-1":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.id(1), false, "beside");
            win.next("f3-2");
            return;
        case "f3-2":
            if (!win.ready(2)) return win.later("two groups");
            App.layout.openChat(win.id(2), false, "beside");
            win.next("f3-3");
            return;
        case "f3-3": {
            if (!win.ready(3) || win.messageDragItem === null) return win.later("three groups");
            const from = win.dgPoint(left.page);
            if (from === null) return win.later("a message that can be dragged");
            win.dgFrom = from;
            win.pressed = vs.map(v => win.convs(v));
            win.taken0 = win.messageDragItem.taken;
            win.dgMove(from.at, Qt.NoButton);
            win.next("f3-hov");
            return;
        }
        case "f3-hov":
            if (left.page.timeline.dragFrom !== win.dgFrom.id) return win.later("the hover names the message");
            win.dgPress(win.dgFrom.at);
            win.next("f3-press");
            return;
        case "f3-press":
            if (App.layout.focusedGroup !== left.groupId) return win.later("the press focuses the first group");
            win.dgMove(win.shift(win.dgFrom.at, 30, 0), Qt.LeftButton);
            win.next("f3-drag");
            return;
        case "f3-drag": {
            if (!win.messageDragItem.dragging) return win.fail("the message drag starts");
            const target = win.pt(vs[2].page, vs[2].page.width / 2, vs[2].page.height / 2);
            win.dgTo = target;
            win.dgMove(win.shift(target, -60, 0), Qt.LeftButton);
            win.dgMove(target, Qt.LeftButton);
            win.next("f3-over");
            return;
        }
        case "f3-over": {
            const drop = win.find(vs[2].page, i => i.objectName === "forwardDrop");
            if (drop === null || !drop.containsDrag) return win.later("the third group's forward area holds the drag");
            if (win.anyShade()) return win.fail("a message drag shows no split indicator");
            win.dgRelease(win.dgTo);
            win.next("f3-done");
            return;
        }
        case "f3-done": {
            if (win.messageDragItem.dragging || win.messageDragItem.taken !== win.taken0 + 1) return win.later("the third group takes the drop");
            if (vs[2].page.composerModel.forwardOf(win.id(2)).count !== 1) return win.fail("one message is staged into the third chat");
            if (App.layout.focusedGroup !== vs[2].groupId || !win.area(vs[2].page).activeFocus) return win.later("the third composer has the keyboard");
            if (!win.same(vs.map(v => win.convs(v)), win.pressed) || App.layout.groupCount !== 3) return win.fail("the layout is unchanged");
            if (win.anyShade()) return win.fail("no indicator left");
            return win.done();
        }

        // ---- narrow ----
        case "narrow-1":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.id(1), false, "focused");
            win.next("nr-2");
            return;
        case "nr-2":
            if (!win.ready(1) || win.tabs(left).length !== 2) return win.later("two tabs");
            win.width = Math.round(win.gu(30));
            win.nrFrames = win.frames;
            win.nrAt = null;
            win.next("nr-3");
            return;
        case "nr-3": {
            if (win.form !== "narrow" || !left.narrow || !left.listed || win.tabs(left).length !== 2) return win.later("the narrow form");
            // The click waits for the narrow form as drawn: two frames since the width changed, the page row at rest
            // and the tab where it stood at the tick before. A click in the first ticks after the change was taken by
            // the window's passing state (STRIKE 1, 2026-11-19, under load: the tab never saw the press; forced by a
            // step that reads the form in the turn of the change, 3 lost clicks of 10).
            const t = win.inView(left, 0);
            const at = win.pt(t, t.width * 0.3, t.height / 2);
            const was = win.nrAt;
            win.nrAt = at;
            if (win.frames < win.nrFrames + 2 || win.pageStack.columnView.moving || was === null || was.x !== at.x || was.y !== at.y) {
                win.update();
                return win.later("the narrow form drawn and at rest");
            }
            win.click(t, t.width * 0.3, t.height / 2);
            win.next("nr-4");
            return;
        }
        case "nr-4": {
            if (left.page.chatModel.conversationId !== win.id(0)) return win.later("a click on a tab shows it (the tab at " + win.nrAt.x + "," + win.nrAt.y + ", " + (win.frames - win.nrFrames) + " frames since the width changed)");
            App.layout.endDrag();
            win.next("nr-4b");
            return;
        }
        case "nr-4b": {
            if (App.layout.savedText() === "") return win.later("the saved layout");
            win.save0 = App.layout.savedText();
            win.taken0 = win.carrier().taken + win.carrier().missed;
            const from = win.tabPt(win.inView(left, 1));
            win.dgFrom = from;
            win.dgPress(from);
            win.dgMove(win.shift(from, 4, 0), Qt.LeftButton);
            win.dgMove(win.shift(from, 40, 0), Qt.LeftButton);
            win.next("nr-5");
            return;
        }
        case "nr-5":
            if (win.carrier().dragging) return win.fail("no drag starts in the narrow form");
            win.dgMove(win.shift(win.dgFrom, 80, 30), Qt.LeftButton);
            win.dgRelease(win.shift(win.dgFrom, 80, 30));
            win.next("nr-6");
            return;
        case "nr-6": {
            if (win.carrier().dragging || win.carrier().taken + win.carrier().missed !== win.taken0) return win.fail("nothing was dragged");
            if (App.layout.savedText() !== win.save0) return win.fail("the layout is unchanged");
            const t = win.inView(left, 1);
            win.click(t, t.width * 0.3, t.height / 2);
            win.next("nr-7");
            return;
        }
        case "nr-7":
            if (left.page.chatModel.conversationId !== win.id(1)) return win.later("a click on a tab still shows it after a press and move: " + left.page.chatModel.conversationId);
            return win.done();
        }
    }

    Timer {
        interval: 180000
        running: true
        onTriggered: win.fail("timeout")
    }
}
"##;

/// The layout `edges` ends with, built by calls: chats 1001 .. 1003 stand for the three chats of the case.
fn expect_edges() -> String {
    let chat = |n: i64| TabKind::Chat(ConversationId(n));
    let mut l = Layout::default();
    for n in 1001..=1003 {
        let _ = l.open(chat(n), How::Pinned, At::Focused);
    }
    let (g1, t2) = l.find_kind(&chat(1002)).expect("tab 2");
    let _ = l.split(t2, g1, Edge4::Right);
    let (g2, _) = l.find_kind(&chat(1002)).expect("group 2");
    let (_, t3) = l.find_kind(&chat(1003)).expect("tab 3");
    let _ = l.split(t3, g2, Edge4::Bottom);
    l.to_saved().replace('"', "\\\"")
}

fn run(case: &str) -> i32 {
    let options = FixtureOptions {
        messages_per_conversation: 20,
        ..FixtureOptions::default()
    };
    let app = App::start(StartOptions {
        launch: Launch::Fixture(options),
        ..StartOptions::default()
    })
    .expect("start the app");
    let handle = app.handle();
    let timer = handle
        .fixture()
        .and_then(|f| f.timer_conversation)
        .map_or(0, |c| c.0);
    let script = SCRIPT
        .replace("DRAG_CASE", case)
        .replace("TIMER_CONV", &timer.to_string())
        .replace("EXPECT_EDGES", &expect_edges());

    cxx_qt::init_crate!(kourier_qt);
    kourier_qt::set_context(UiContext {
        app: handle.clone(),
    });
    // A restored (empty) layout: the layout is kept in the preference from the start, so `savedText()` reads it.
    kourier_qt::set_options(UiOptions {
        restore_seed: Some(Layout::default().to_saved()),
        ..UiOptions::default()
    });
    let mut qt = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        kourier_qt::install_image_provider(engine.as_mut());
        engine.load_data(
            &QByteArray::from(script.as_str()),
            &QUrl::from("qrc:/qt/qml/app/kourier/qml/drag_win_ui_test.qml"),
        );
    }
    let code = qt.as_mut().map_or(1, |q| q.exec());
    drop(engine);
    kourier_qt::media::set_store(None);
    if code == 0 {
        app.shutdown();
    }
    code
}

fn main() {
    support::answer_list("drag_win_ui");
    // SAFETY: single-threaded test binary, before the app and Qt start.
    unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    // SAFETY: as above.
    unsafe { std::env::set_var("QT_FORCE_STDERR_LOGGING", "1") };
    if let Ok(case) = std::env::var("KOURIER_DRAG_WIN_CASE") {
        std::process::exit(run(&case));
    }
    let exe = std::env::current_exe().expect("the test binary");
    let only = std::env::var("KOURIER_DRAG_WIN_ONLY").unwrap_or_default();
    let mut failed = 0;
    for case in [
        "reorder", "between", "edges", "noops", "rows", "forward3", "narrow",
    ] {
        if !only.is_empty() && !only.split(',').any(|c| c == case) {
            continue;
        }
        let out = Command::new(&exe)
            .env("KOURIER_DRAG_WIN_CASE", case)
            .output()
            .expect("run a case");
        let said = String::from_utf8_lossy(&out.stderr);
        print!("{}", String::from_utf8_lossy(&out.stdout));
        eprint!("{said}");
        let errors = support::script_errors(&said);
        for line in &errors {
            println!("    script error: {line}");
        }
        if out.status.success() && errors.is_empty() {
            println!("drag and drop in the main window: {case} ... ok");
        } else {
            println!(
                "drag and drop in the main window: {case} ... FAILED ({})",
                out.status
            );
            failed += 1;
        }
    }
    if failed == 0 {
        println!("\ntest result: ok. 1 passed; 0 failed");
    } else {
        println!("\ntest result: FAILED. 0 passed; 1 failed");
        std::process::exit(1);
    }
}
