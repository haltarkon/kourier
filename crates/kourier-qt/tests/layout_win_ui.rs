//! The groups in the real main window (the old `split_win_ui`, mapped onto `App.layout`): list |
//! workbench over the real core on the fake network, offscreen, `harness = false`, real mouse and
//! key events (`TestEvent`):
//!
//! - `wide`: a second group opens to the side (the stack is list, workbench; two group views side
//!   by side; the focused group's shown tab carries the accent line and the other's has none); a
//!   press on a group's timeline focuses it, a click in its composer gives it the keyboard; the
//!   composers keep their own text; F6 and Shift+F6 go list, left group, right group; Escape
//!   reaches the focused group's selection only; the overflow menu's Close Chat closes a group (the keyboard goes
//!   to the group that takes the focus), and the last chat closes into the placeholder with the keyboard on the list;
//! - `chooser`: the toolbar's "Open to the Side" starts the chooser (the list's banner, Escape, a real
//!   click on a row opens beside), F3 on a focused row opens it beside, elsewhere it starts and ends
//!   the chooser;
//! - `drag` (a seeded layout of two groups): a real mouse drag of the divider moves both groups live
//!   and writes the preference once, at the release; a double click gives equal shares;
//! - `restore`: a start with a whole layout stored (the test seed `UiOptions::restore_seed` is the
//!   saved text): groups, tabs, the shown tab and pin state of each, the focused group and the
//!   divider come back, the focus stays put; `restoregone`: a group whose chats are gone is not
//!   restored;
//! - `restoresettings` (L7a): a stored layout with a Settings tab in the second group, between two chats and the
//!   shown one: the tab comes back in its group and place, the group shows the Settings page (made by the window,
//!   About closed) and the saved text still holds the tab;
//! - `restoreperson` and `restoregroup` (L7b): a stored layout with a details tab: a person's page right after its
//!   chat's tab in the first group (shown), and a group page with no chat tab before it; each comes back in its group
//!   and place, its page asked for again at its bottom level (the person's name, the group's), the origin chat known
//!   only for the first (Back shows the chat, with none the tab closes) and the saved text still holds the tab;
//! - `forms` (a 1500 px start, a seeded grid of three groups, two side by side, the right one split in two): the
//!   window made narrower step by step full -> rail -> narrow -> rail -> full; at each width `form`, the list's rail,
//!   the page stack and the group views shown, the three composers keep their drafts, widening shows the layout as
//!   it was (the saved text is the same); the rail's rows (avatar only, the name as tooltip and accessible name, no
//!   search field); a real click and the keys Down and Return on a rail row open that chat as a preview in the
//!   focused group;
//! - `narrow` (a 600 px start, the same groups): the tab row holds every tab of every group in reading order, the
//!   current one is the focused group's shown tab; a real click on a tab of another group focuses that group (its
//!   timeline model, its composer has the keyboard); a close button keeps the workbench and shows the tab that
//!   becomes active; Back shows the list and a click on a list row the workbench; F6 and Shift+F6 go through the
//!   groups in reading order and the list; the drawer button (its tooltip and accessible name are the handle's
//!   words, a Tab stop reached by Shift+Tab from the tabs, a click opens the drawer); closing the last tab of all
//!   shows the list with the keyboard on it;
//!   (L6a: Ctrl+PgDn there shows the next tab of the focused group and the one row follows;)
//! - `rtl` (L9a, the `forms` grid in a window mirrored by `LayoutMirroring`): the layout's first group stands at the
//!   window's right, the second and third at the left (the column of two), the divider between; a real drag of the
//!   divider to the LEFT makes the first group wider and the saved share of the first part grows; a real drag of a
//!   tab onto the LEFT edge of the first group (drawn at the right) makes a group that stands left of it on screen,
//!   the model's edge being the other one (the saved order is first, new, column);
//! - `narrowwide`: a narrow start with the three groups, then the window widened: the grid comes back as saved;
//! - `dragmsg`: a real press, moves and a release from a bubble of the left group to the right
//!   group's chat: the drop stages ONE message into the right composer and focuses that group, a
//!   drag on text selects, a drop on the chat the drag came from is missed, a selection is carried
//!   whole; with one group no drag starts. `KOURIER_LAYOUT_WIN_SHOTS=<dir>` writes pictures.
//!
//! The parent runs the cases as children and fails on a script error (`TypeError`, "Unable to assign").

mod support;

use std::process::Command;

use cxx_qt_lib::{QByteArray, QGuiApplication, QQmlApplicationEngine, QUrl};
use kourier_app::{App, FixtureOptions, Launch, StartOptions};
use kourier_model::ConversationId;
use kourier_qt::{UiContext, UiOptions};
use kourier_viewmodel::layout::{At, DividerId, Edge4, How, Layout, TabKind};

const SCRIPT: &str = r##"
import QtQuick
import QtQml
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import app.kourier

// The app's own main window is the root: list | workbench.
MainWindow {
    id: win

    width: LAYOUT_WIDTH
    height: 800
    visible: true

    readonly property string kase: "LAYOUT_CASE"
    property string step: "start"
    property int waits: 0
    property var ev: null
    property real first: 0
    property real second: 0
    property real third: 0
    property real firstMsg: 0
    property real secondMsg: 0
    property bool busy: false
    property int quiet: 0
    property var stableItem: null
    property string stableKey: ""
    property int stableTicks: 0
    property var dgFrom: null
    property var dgTo: null
    property real shareBefore: 0
    property int dgTaken: 0
    property int dgMissed: 0
    property real dgNewest: 0
    property var dgText: null
    property var dgIds: []
    property string textBefore: ""
    property real widthBefore: 0
    property int rowCountBefore: 0
    property real fourth: 0
    property real fifth: 0
    property real sixth: 0
    property string saved0: ""
    property int focus0: 0
    property int fi: 0
    property var formSteps: []
    property real viaRail: 0

    onClosedForGood: {}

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
    // A picture of the window for a look by hand, only when the run names a folder.
    function snap(name: string): void {
        if ("LAYOUT_SHOTS" !== "") {
            App.saveScreenshot(win, "LAYOUT_SHOTS/" + name + ".png");
        }
    }
    function key(k: int, modifiers: int): void {
        if (!win.ev.keyClick(k, modifiers, -1)) {
            win.fail("the key event was not delivered");
        }
    }
    function click(item: Item, x: real, y: real): void {
        if (!win.ev.mouseClick(item, x, y, Qt.LeftButton, Qt.NoModifier, -1)) {
            win.fail("the mouse event was not delivered");
        }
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
    // The conversation list page (the first page of the stack).
    function lp(): Item {
        return win.pageStack.get(0);
    }
    // The chooser's banner is shown (the list makes it only while the chooser stands: null otherwise).
    function bannerShown(): bool {
        const bn = win.lp().chooseBanner;
        return bn !== null && bn.visible;
    }
    // The list's row of chat `id` takes the keyboard and is the current one (false: no such row yet).
    function focusRow(id: real): bool {
        const l = win.lp().conversations;
        for (let i = 0; i < l.count; ++i) {
            const r = win.listRow(l, i);
            if (r && r.conversationId === id) {
                l.forceActiveFocus(Qt.TabFocusReason);
                l.currentIndex = i;
                return l.activeFocus && l.currentIndex === i;
            }
        }
        return false;
    }
    // The action of `page` with this object name (null: none).
    function act(page: Item, name: string): var {
        for (const a of page.actions) {
            if (a.objectName === name) {
                return a;
            }
        }
        return null;
    }
    // The header's "Open Chat Beside" / "Close This Chat" button of `page` (null: not drawn yet).
    // `item` has stood still (place and size) for three ticks in a row: a toolbar button that is still being
    // laid out takes a click on whatever lies at its old place.
    function stable(item: Item): bool {
        const at = item.mapToItem(win.contentItem, 0, 0);
        const key = at.x + "," + at.y + "," + item.width + "," + item.height;
        if (win.stableItem !== item || win.stableKey !== key) {
            win.stableItem = item;
            win.stableKey = key;
            win.stableTicks = 0;
        } else {
            win.stableTicks += 1;
        }
        return win.stableTicks >= 3;
    }
    function actionButton(page: Item, name: string): Item {
        const top = page !== null && page.globalToolBarItem !== null && page.globalToolBarItem !== undefined ? page.globalToolBarItem : win.contentItem;
        const b = win.find(top, i => i.visible && i.width > 0 && ((i.kirigamiAction !== undefined && i.kirigamiAction !== null && i.kirigamiAction.objectName === name) || (i.action !== undefined && i.action !== null && i.action.objectName === name)));
        return b !== null && win.stable(b) ? b : null;
    }
    function gu(n: real): real {
        return Kirigami.Units.gridUnit * n;
    }
    // The composer's own text area (Forward's card stands first in the composer, and a combo's text field would match a search).
    function area(page: Item): Item {
        return page.composer?.textArea ?? null;
    }
    function newestMessage(page: Item): real {
        const list = page.timeline.rowList;
        for (let i = 0; i < list.count; ++i) {
            const id = list.itemAtIndex(i)?.messageId ?? 0;
            if (id > 0) {
                return id;
            }
        }
        return 0;
    }
    // S5, the drag. The pointer in the window's content: a move with `buttons` held, a press and a release of the
    // left button.
    function dgMove(at: point, buttons: int): void {
        if (!win.ev.mouseMove(win.contentItem, at.x, at.y, -1, buttons, Qt.NoModifier)) win.fail("the mouse move was not delivered");
    }
    function dgPress(at: point): void {
        if (!win.ev.mousePress(win.contentItem, at.x, at.y, Qt.LeftButton, Qt.NoModifier, -1)) win.fail("the mouse press was not delivered");
    }
    function dgRelease(at: point): void {
        if (!win.ev.mouseRelease(win.contentItem, at.x, at.y, Qt.LeftButton, Qt.NoModifier, -1)) win.fail("the mouse release was not delivered");
    }
    function dgShift(at: point, dx: real, dy: real): point {
        return Qt.point(at.x + dx, at.y + dy);
    }
    // The middle of `page` in the window's content.
    function dgCentre(page: Item): point {
        return page.mapToItem(win.contentItem, page.width / 2, page.height / 2);
    }
    // A point of a message in `page`'s timeline where a drag starts (the row's own rule, `dragStartAt`), well inside
    // the view and with room for a move to the right: `{ id, at }` (`at` in the window's content); null: none yet.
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
    // A message's text in `page`'s timeline that selects by the mouse, of 12 characters or more, whose first
    // character lies well inside the view with room for a move to the right (null: none yet).
    function dgTextItem(page: Item): var {
        const view = page.timeline;
        const list = view.rowList;
        for (let i = 0; i < list.count; ++i) {
            const d = list.itemAtIndex(i);
            if (d === null || (d.messageId ?? 0) <= 0) continue;
            const t = win.find(d, c => c.visible && c.selectByMouse === true && c.length !== undefined && c.length >= 12 && c.width >= 70);
            if (t === null) continue;
            const r = t.positionToRectangle(0);
            const v = t.mapToItem(view, r.x + 3, r.y + r.height / 2);
            if (v.x < 10 || v.y < 30 || v.y > view.height - 30 || v.x + 80 > view.width - 20) continue;
            return t;
        }
        return null;
    }
    // Two messages of `page`'s timeline that can be forwarded, their rows' middles inside the view (ids; [] for
    // none yet).
    function dgTwo(page: Item): var {
        const view = page.timeline;
        const list = view.rowList;
        const ids = [];
        for (let i = 0; i < list.count && ids.length < 2; ++i) {
            const d = list.itemAtIndex(i);
            if (d === null || d.dragStartAt === undefined || (d.messageId ?? 0) <= 0 || d.actions?.forward !== true) continue;
            const v = d.mapToItem(view, d.width / 2, d.height / 2);
            if (v.y < 30 || v.y > view.height - 30) continue;
            ids.push(d.messageId);
        }
        return ids.length === 2 ? ids : [];
    }

    // The group views in reading order.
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

    // The tab with the accent line in `view` (null: none shows it).
    function accentOf(view: Item): Item {
        for (let i = 0; i < view.tabButtons.count; ++i) {
            const t = view.tabButtons.itemAt(i);
            if (t !== null && t.accent.visible) return t.accent;
        }
        return null;
    }

    // Every group shows its chat with rows (exactly `n` groups).
    function ready(n: int): bool {
        const vs = win.views();
        if (vs.length !== n || n === 0) return false;
        for (const v of vs) {
            const p = v.page;
            if (!p.open || p.chatModel.count <= 0 || p.chatModel.loading || p.timeline.rowList.count <= 0 || win.area(p) === null) return false;
        }
        return true;
    }

    // The focused group's view (null: none yet).
    function focusedView(): Item {
        for (const v of win.views()) {
            if (v.focused) return v;
        }
        return null;
    }
    // The tab button of chat `conv` in the tab row of `view` (null: none).
    function tabOf(view: Item, conv: real): Item {
        for (let i = 0; i < view.tabButtons.count; ++i) {
            const t = view.tabButtons.itemAt(i);
            if (t !== null && t.model.conversationId === conv) return t;
        }
        return null;
    }
    // The chats of the tab row of `view`, in the row's order.
    function rowChats(view: Item): var {
        const out = [];
        for (let i = 0; i < view.tabButtons.count; ++i) {
            const t = view.tabButtons.itemAt(i);
            out.push(t === null ? 0 : t.model.conversationId);
        }
        return out;
    }
    // The texts of the composers in reading order.
    function drafts(): var {
        return win.views().map(v => win.area(v.page) === null ? "?" : win.area(v.page).text);
    }
    // The group views that stand in the window's row now (the narrow form lists the focused one only).
    function listedViews(): var {
        return win.views().filter(v => v.listed);
    }
    // One typed letter in the composer of `view`, once its composer holds the keyboard and the group the focus.
    function typed(view: Item, letter: int): bool {
        const a = win.area(view.page);
        if (a === null) return false;
        if (!a.activeFocus || App.layout.focusedGroup !== view.groupId) {
            if (win.waits % 10 === 3) win.click(a, 10, 10);
            return false;
        }
        win.key(letter, Qt.NoModifier);
        return true;
    }
    // The focused group of a narrow window shows its chat with rows (the workbench stands last in the stack).
    function narrowReady(): bool {
        const v = win.focusedView();
        if (v === null || !v.listed || win.pageStack.lastItem !== win.workbench) return false;
        const p = v.page;
        return p.open && p.chatModel.count > 0 && !p.chatModel.loading && p.timeline.rowList.count > 0 && win.area(p) !== null;
    }
    // What a window of this form stands on (the stack, the list's rail, the group views); "" when it does.
    function formProblem(form: string): string {
        if (win.form !== form) return "wait: the form " + form + " (now " + win.form + ")";
        const lp = win.lp();
        if (lp.rail !== (form === "rail")) return "the list's rail is " + lp.rail + " in the form " + form;
        if (win.wideScreen !== (form !== "narrow")) return "wideScreen follows the form";
        if (win.workbench === null || win.pageStack.depth !== 2 || win.pageStack.get(1) !== win.workbench) return "the stack is list, workbench (depth " + win.pageStack.depth + ")";
        const vs = win.views();
        if (vs.length !== 3) return "wait: three group views";
        const listed = win.listedViews();
        if (form === "narrow") {
            if (listed.length !== 1 || !listed[0].focused || !listed[0].narrow) return "the narrow form lists the focused group alone: " + listed.length;
            if (listed[0].tabButtons.count !== 4) return "wait: the focused group's row holds all four tabs (" + listed[0].tabButtons.count + ")";
            return "";
        }
        for (const v of vs) {
            if (!v.listed || !v.visible || v.narrow || v.width < win.gu(20) - 2) return "every group is shown at its minimum or more: " + v.width;
        }
        if (vs[0].tabButtons.count !== 2 || vs[1].tabButtons.count !== 1 || vs[2].tabButtons.count !== 1) return "wait: each group's own tabs";
        if (lp.rail && Math.abs(lp.width - lp.railWidth) > 1) return "wait: the rail is its width (" + lp.width + ")";
        return "";
    }

    // The window's x of the divider item (or null).
    function divider(): Item {
        return win.workbench !== null ? win.workbench.dividers.itemAt(0) : null;
    }

    // The width a group has, rounded.
    function widthOf(view: Item): real {
        return Math.round(view.width);
    }

    Timer {
        interval: 40
        repeat: true
        running: true
        onTriggered: {
            if (win.busy) {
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

    function tick(): void {
        const vs = win.views();
        const left = vs.length > 0 ? vs[0] : null;
        const right = vs.length > 1 ? vs[1] : null;
        switch (win.step) {
        case "start":
            if (!win.started || !App.hasAccounts || App.conversationAt(1) === 0) return win.later("the list");
            win.ev = Qt.createQmlObject("import QtTest\nTestEvent {}", win.contentItem, "layout_win_ui_events.qml");
            win.first = App.conversationAt(0);
            win.second = App.conversationAt(1);
            win.third = App.conversationAt(2);
            if (win.kase === "restoreperson" || win.kase === "restoregroup") {
                win.next("dr-wait");
                return;
            }
            if (win.kase === "restore" || win.kase === "restoregone" || win.kase === "drag" || win.kase === "restoresettings") {
                // The seed stores a layout over rows 1, 2 and 3 of the list: nothing is opened here, the window restores it.
                win.first = App.conversationAt(1);
                win.second = App.conversationAt(2);
                win.third = App.conversationAt(3);
                win.next(win.kase === "drag" ? "dv-wait" : win.kase === "restoresettings" ? "rt-wait" : "rs-wait");
                return;
            }
            if (win.kase === "forms" || win.kase === "narrow" || win.kase === "narrowwide" || win.kase === "rtl") {
                // The seed stores a grid over rows 1 to 4: [row 1, row 4] | [row 2 over row 3]; the window restores it.
                win.first = App.conversationAt(1);
                win.second = App.conversationAt(2);
                win.third = App.conversationAt(3);
                win.fourth = App.conversationAt(4);
                win.fifth = App.conversationAt(6);
                win.sixth = App.conversationAt(7);
                win.next(win.kase === "forms" ? "fm-wait" : win.kase === "narrow" ? "nr-wait" : win.kase === "rtl" ? "ml-wait" : "nw-wait");
                return;
            }
            win.openConversation(win.first);
            win.next(win.kase === "chooser" ? "ch-open" : win.kase === "dragmsg" ? "dg-open" : "opened");
            return;

        // ---- wide ----
        case "opened":
            if (App.timeline.conversationId !== win.first || win.chatPage === null || App.timeline.count === 0 || App.timeline.loading) return win.later("the first chat");
            App.layout.openChat(win.second, false, "beside");
            win.next("split");
            return;
        case "split":
            if (!win.ready(2)) return win.later("both groups");
            if (App.layout.focusedGroup !== right.groupId || win.activeChat !== right.page) return win.fail("the new group is the focused one");
            if (App.timeline !== right.page.chatModel || App.composer !== right.page.composerModel) return win.fail("App.timeline follows the focused group");
            if (win.pageStack.depth !== 2 || win.pageStack.get(0) !== win.lp() || win.pageStack.get(1) !== win.workbench) return win.fail("the stack is list, workbench (depth " + win.pageStack.depth + ")");
            if (right.x <= left.x) return win.fail("the second group stands right of the first");
            if (Math.abs(left.width - right.width) > 60 || right.x + right.width > win.workbench.width + 1) return win.later("the groups share the room: " + left.width + " and " + right.width + ", workbench " + win.workbench.width);
            if (!right.page.focused || left.page.focused) return win.fail("the pages' focused flags follow the group");
            if (win.accentOf(right) === null || win.accentOf(left) !== null) return win.fail("only the focused group's shown tab has the accent line: right " + win.accentOf(right) + ", left " + win.accentOf(left) + ", focused " + right.focused + "/" + left.focused + ", tabs " + right.tabButtons.count);
            win.next("press-left");
            return;
        case "press-left":
            // A real press on the other group's timeline focuses it, and what is under the press still gets it.
            win.click(left.page.timeline, left.page.timeline.width / 2, 60);
            win.next("press-left-done");
            return;
        case "press-left-done":
            if (App.layout.focusedGroup !== left.groupId) return win.later("a press on the left group focuses it");
            if (win.activeChat !== left.page || App.timeline !== left.page.chatModel) return win.fail("activeChat follows the press");
            if (win.accentOf(left) === null || win.accentOf(right) !== null) return win.later("the accent line follows");
            win.click(right.page.timeline, right.page.timeline.width / 2, 60);
            win.next("press-right-done");
            return;
        case "press-right-done":
            if (App.layout.focusedGroup !== right.groupId) {
                // (The press of the step before may have met a view still being laid out: press again.)
                if (win.waits % 10 === 3) win.click(right.page.timeline, right.page.timeline.width / 2, 80);
                return win.later("a press on the right group focuses it (focused " + App.layout.focusedGroup + ", left " + left.groupId + ", right " + right.groupId + ", keyboard in " + win.activeFocusItem + ", right at " + right.x + "+" + right.width + ", tl " + right.page.timeline.mapToItem(win.contentItem, 0, 0).x + ")");
            }
            win.click(win.area(left.page), 10, 10);
            win.next("typing-left");
            return;
        case "typing-left":
            if (App.layout.focusedGroup !== left.groupId || !win.area(left.page).activeFocus) {
                if (win.waits % 10 === 3) win.click(win.area(left.page), 10, 10);
                return win.later("the left composer has the keyboard and the focus (focused " + App.layout.focusedGroup + ", keyboard in " + win.activeFocusItem + ")");
            }
            win.key(Qt.Key_A, Qt.NoModifier);
            win.key(Qt.Key_B, Qt.NoModifier);
            if (win.area(left.page).text !== "ab") return win.fail("typed text lands in the left composer: " + win.area(left.page).text);
            win.click(win.area(right.page), 10, 10);
            win.next("typing-right");
            return;
        case "typing-right":
            if (App.layout.focusedGroup !== right.groupId || !win.area(right.page).activeFocus) {
                if (win.waits % 10 === 3) win.click(win.area(right.page), 10, 10);
                return win.later("the right composer has the keyboard and the focus (focused " + App.layout.focusedGroup + ", keyboard in " + win.activeFocusItem + ")");
            }
            win.key(Qt.Key_C, Qt.NoModifier);
            win.key(Qt.Key_D, Qt.NoModifier);
            if (win.area(right.page).text !== "cd" || win.area(left.page).text !== "ab") return win.fail("each text stays with its group: " + win.area(left.page).text + " / " + win.area(right.page).text);
            win.next("f6-list");
            return;
        case "f6-list":
            // F6: list, left group, right group, list; Shift+F6 the other way.
            win.lp().conversations.forceActiveFocus(Qt.TabFocusReason);
            if (!win.within(win.activeFocusItem, win.lp())) return win.fail("the list has the keyboard");
            win.key(Qt.Key_F6, Qt.NoModifier);
            if (!left.page.timeline.rowList.activeFocus || App.layout.focusedGroup !== left.groupId) return win.fail("F6 from the list reaches the left timeline and focuses its group");
            win.key(Qt.Key_F6, Qt.NoModifier);
            if (!right.page.timeline.rowList.activeFocus || App.layout.focusedGroup !== right.groupId) return win.fail("F6 reaches the right timeline");
            win.key(Qt.Key_F6, Qt.NoModifier);
            if (!win.within(win.activeFocusItem, win.lp())) return win.fail("F6 from the right chat reaches the list");
            win.key(Qt.Key_F6, Qt.ShiftModifier);
            if (!right.page.timeline.rowList.activeFocus || App.layout.focusedGroup !== right.groupId) return win.fail("Shift+F6 from the list reaches the right chat");
            win.key(Qt.Key_F6, Qt.ShiftModifier);
            if (!left.page.timeline.rowList.activeFocus || App.layout.focusedGroup !== left.groupId) return win.fail("Shift+F6 reaches the left chat");
            win.firstMsg = win.newestMessage(left.page);
            win.secondMsg = win.newestMessage(right.page);
            if (win.firstMsg === 0 || win.secondMsg === 0) return win.later("a message in each group");
            win.next("select");
            return;
        case "select":
            // The selection mode is per group.
            left.page.chatModel.selectStart(win.firstMsg);
            right.page.chatModel.selectStart(win.secondMsg);
            if (!left.page.chatModel.selecting || !right.page.chatModel.selecting) return win.fail("both groups select");
            right.page.timeline.rowList.forceActiveFocus(Qt.TabFocusReason);
            if (App.layout.focusedGroup !== right.groupId) return win.fail("the keyboard entering the right group focuses it");
            win.key(Qt.Key_Escape, Qt.NoModifier);
            win.next("escaped-right");
            return;
        case "escaped-right":
            if (right.page.chatModel.selecting) return win.later("Escape ends the focused group's selection");
            if (!left.page.chatModel.selecting) return win.fail("Escape reached the other group");
            left.page.timeline.rowList.forceActiveFocus(Qt.TabFocusReason);
            if (App.layout.focusedGroup !== left.groupId) return win.fail("the keyboard entering the left group focuses it");
            win.key(Qt.Key_Escape, Qt.NoModifier);
            win.next("escaped-left");
            return;
        case "escaped-left": {
            if (left.page.chatModel.selecting) return win.later("Escape ends the left selection");
            // The toolbar's Close Chat of the right group closes its tab and, with it, the group.
            const close = win.act(right.page, "closeAction");
            if (close === null) return win.fail("the page has a Close Chat action");
            App.layout.focus(right.groupId);
            close.trigger();
            win.next("closed");
            return;
        }
        case "closed":
            if (App.layout.groupCount !== 1) return win.later("the group went with its last tab");
            if (win.pageStack.depth !== 2 || win.activeChat.chatModel.conversationId !== win.first) return win.fail("list and workbench remain, the first chat is the focused one");
            // Design §4: the keyboard goes to the composer of the group that takes the focus, not to the list.
            if (win.lp().conversations.activeFocus || !win.area(win.chatPage).activeFocus) return win.later("the keyboard goes to the remaining group's composer");
            if (win.accentOf(win.views()[0]) === null) return win.fail("the lone group is the focused one");
            {
                const close = win.act(win.chatPage, "closeAction");
                close.trigger();
            }
            win.next("closed-last");
            return;
        case "closed-last":
            if (App.timeline.conversationId !== 0) return win.later("the last chat closes");
            if (App.layout.groupCount !== 1 || win.pageStack.depth !== 2) return win.fail("the last group stays, empty");
            if (!win.lp().conversations.activeFocus) return win.later("the keyboard is on the list");
            console.warn("PASS");
            Qt.exit(0);
            return;

        // ---- the chooser ----
        case "ch-open":
            if (App.timeline.conversationId !== win.first || win.chatPage === null || App.timeline.count === 0 || App.timeline.loading) return win.later("the first chat");
            {
                const b = win.act(win.chatPage, "besideAction");
                if (b === null || !b.visible) return win.later("the toolbar's Open to the Side");
                b.trigger();
            }
            win.next("ch-banner");
            return;
        case "ch-banner":
            if (!win.choosingBeside || !win.bannerShown()) return win.later("the chooser's banner");
            if (!win.lp().conversations.activeFocus) return win.later("the keyboard is on the list");
            win.key(Qt.Key_Escape, Qt.NoModifier);
            win.next("ch-esc");
            return;
        case "ch-esc":
            if (win.choosingBeside) return win.later("Escape ends the chooser");
            if (App.layout.groupCount !== 1) return win.fail("nothing opened");
            win.act(win.chatPage, "besideAction").trigger();
            win.next("ch-click");
            return;
        case "ch-click": {
            if (!win.choosingBeside || !win.bannerShown()) return win.later("the chooser again");
            const row = win.rowOfConversation(win.second);
            if (row === null) return win.later("the row of the second chat");
            win.click(row, row.width / 2, row.height / 2);
            win.next("ch-picked");
            return;
        }
        case "ch-picked":
            if (App.layout.groupCount !== 2 || !win.ready(2)) return win.later("the picked chat opens in a second group");
            if (win.choosingBeside) return win.fail("a pick ends the chooser");
            if (win.activeChat.chatModel.conversationId !== win.second) return win.fail("the new group is focused");
            if (right.page.chatModel.conversationId !== win.second || left.page.chatModel.conversationId !== win.first) return win.fail("beside means to the right");
            // F3 on a focused row whose chat has no tab opens it beside.
            if (!win.focusRow(win.third)) return win.later("the list's row of the third chat");
            win.key(Qt.Key_F3, Qt.NoModifier);
            win.next("f3-row");
            return;
        case "f3-row":
            if (App.layout.groupCount !== 3 || !App.layout.hasTab(win.third)) return win.later("F3 on a row opens its chat beside");
            // F3 on a row whose chat has a tab starts the chooser, and ends it.
            if (!win.focusRow(win.first)) return win.later("the row of the first chat");
            win.key(Qt.Key_F3, Qt.NoModifier);
            win.next("f3-choose");
            return;
        case "f3-choose":
            if (!win.choosingBeside) return win.later("F3 starts the chooser");
            if (App.layout.groupCount !== 3) return win.fail("nothing opened");
            win.key(Qt.Key_F3, Qt.NoModifier);
            win.next("f3-ended");
            return;
        case "f3-ended":
            if (win.choosingBeside) return win.later("F3 ends the chooser");
            // The list's row menu offers Open to the Side only for a chat without a tab.
            if (App.layout.hasTab(win.first) !== true || App.layout.chatShown(win.first) !== true) return win.fail("the first chat is a shown tab");
            console.warn("PASS");
            Qt.exit(0);
            return;

        // ---- the divider ----
        case "dv-wait": {
            if (!win.ready(2)) return win.later("both restored groups");
            const d = win.divider();
            if (d === null || !win.stable(d)) return win.later("the divider");
            win.textBefore = App.layout.savedText();
            win.widthBefore = left.width;
            const at = d.mapToItem(win.contentItem, d.width / 2, d.height / 2);
            win.dgFrom = at;
            win.dgMove(at, Qt.NoButton);
            win.dgPress(at);
            for (let i = 1; i <= 10; ++i) win.dgMove(Qt.point(at.x + 8 * i, at.y), Qt.LeftButton);
            win.next("dv-dragging");
            return;
        }
        case "dv-dragging":
            // Ten moves: the groups follow live (the first grew by about 80 px, within the room's limit), nothing is saved yet.
            if (left.width < win.widthBefore + 50) return win.later("the divider moved the first group: " + left.width + " from " + win.widthBefore);
            if (App.layout.savedText() !== win.textBefore) return win.fail("nothing is written while the drag goes on");
            if (Math.abs(left.width + right.width - win.workbench.width) > 2) return win.fail("the groups still fill the workbench");
            win.dgRelease(Qt.point(win.dgFrom.x + 80, win.dgFrom.y));
            win.next("dv-released");
            return;
        case "dv-released":
            if (App.layout.savedText() === win.textBefore) return win.later("the release writes the layout once");
            win.textBefore = App.layout.savedText();
            win.quiet = 0;
            win.next("dv-quiet");
            return;
        case "dv-quiet":
            if (App.layout.savedText() !== win.textBefore) return win.fail("nothing more is written");
            if (++win.quiet < 15) return;
            // A double click gives equal shares.
            {
                const d = win.divider();
                const p = d.mapToItem(win.contentItem, d.width / 2, d.height / 2);
                if (!win.ev.mouseDoubleClickSequence(win.contentItem, p.x, p.y, Qt.LeftButton, Qt.NoModifier, -1)) return win.fail("the double click was not delivered");
            }
            win.next("dv-equal");
            return;
        case "dv-equal":
            if (Math.abs(left.width - right.width) > 2) return win.later("equal shares after a double click: " + left.width + " / " + right.width);
            // A drag far past the edge stops at a group's minimum (20 grid units).
            {
                const d = win.divider();
                const at = d.mapToItem(win.contentItem, d.width / 2, d.height / 2);
                win.dgFrom = at;
                win.dgPress(at);
                for (let i = 1; i <= 8; ++i) win.dgMove(Qt.point(at.x - 1000 * i / 8, at.y), Qt.LeftButton);
                win.dgRelease(Qt.point(at.x - 1000, at.y));
            }
            win.next("dv-clamp");
            return;
        case "dv-clamp":
            if (left.width < win.gu(20) - 3) return win.fail("a group is never under 20 grid units: " + left.width);
            if (left.width > win.gu(20) + 3) return win.later("the first group is at its minimum: " + left.width);
            console.warn("PASS");
            Qt.exit(0);
            return;

        // ---- the restore ----
        case "rt-wait": {
            if (win.views().length !== 2 || !win.started) return win.later("both restored groups");
            const v = win.views()[1];
            const kinds = [];
            for (let i = 0; i < v.tabButtons.count; ++i) kinds.push(v.tabButtons.itemAt(i)?.model.kind);
            if (kinds.join() !== "chat,settings,chat") return win.later("the tabs of the second group: " + kinds.join());
            if (!v.settingsShown || win.settingsPage === null || !win.settingsPage.visible || win.settingsPage.parent !== v.settingsHost) return win.later("the group shows the Settings page");
            if (win.settingsPage.about !== null) return win.fail("About is closed");
            if (v.page.visible) return win.fail("the chat page is hidden behind Settings");
            if (App.layout.focusedGroup !== v.groupId || !App.layout.settingsShown) return win.later("the saved focus: the group with Settings");
            const saved = JSON.parse(App.layout.savedText());
            if (saved.groups[1].tabs.map(t => t.kind.Chat ? "chat" : t.kind).join() !== "chat,Settings,chat" || saved.groups[1].tabs[saved.groups[1].active].kind !== "Settings") return win.later("the preference holds the Settings tab, active");
            console.warn("PASS");
            Qt.exit(0);
            return;
        }
        case "dr-wait": {
            // (The seed holds real ids: group 1 = the person's chat, then her page, then group 2.)
            const v = win.views()[0];
            if (win.views().length !== 2 || !win.started || v === undefined) return win.later("both restored groups");
            const kinds = [];
            for (let i = 0; i < v.tabButtons.count; ++i) kinds.push(v.tabButtons.itemAt(i)?.model.kind);
            const person = win.kase === "restoreperson";
            if (kinds.join() !== (person ? "chat,person" : "chat,group")) return win.later("the tabs of the first group: " + kinds.join());
            const p = win.details.panel;
            if (!v.detailsShown || p === null || !p.visible || p.parent !== v.detailsHost || !p.loaded) return win.later("the group shows the page, loaded");
            if (v.page.visible) return win.fail("the chat page is hidden behind the page");
            if (p.level !== (person ? "person" : "group") || p.levels.length !== 1) return win.fail("the page starts at its bottom level: " + JSON.stringify(p.levels));
            if (person && (App.person.name === "" || App.layout.detailsOrigin !== DET_PERSON)) return win.later("her page, her chat is the origin");
            if (!person && (App.group.name === "" || App.layout.detailsOrigin !== 0)) return win.later("the group's page, no origin");
            const saved = JSON.parse(App.layout.savedText());
            if (saved.groups[0].tabs.length !== 2) return win.fail("the preference holds the tab");
            // (A restored page has no keyboard and the stack's current page is the list: a click on the page gives it both.)
            win.pageStack.currentIndex = 1;
            p.forceActiveFocus();
            win.key(Qt.Key_Left, Qt.AltModifier);
            win.next("dr-back");
            return;
        }
        case "dr-back": {
            const v = win.views()[0];
            if (App.layout.hasDetails) return win.later("Back closes the preview tab: levels " + JSON.stringify(win.details.panel.levels) + " focus " + (win.activeFocusItem?.objectName ?? "none") + " shown " + App.layout.detailsShown + " group " + App.layout.detailsGroup + " focused " + App.layout.focusedGroup + " stack " + win.pageStack.currentIndex + "/" + win.pageStack.depth);
            if (win.kase === "restoreperson" && (App.layout.focusedGroup !== v.groupId || !v.page.visible || App.timeline.conversationId !== DET_PERSON)) return win.later("Back shows the origin chat");
            console.warn("PASS");
            Qt.exit(0);
            return;
        }
        case "rs-wait":
            if (win.kase === "restoregone") {
                if (App.layout.groupCount !== 1) return win.later("one group is left");
                if (App.timeline.conversationId !== win.second || win.chatPage === null || App.timeline.count === 0 || App.timeline.loading) return win.later("the group that stays opens");
                if (App.layout.tabOfChat(win.second) === 0 || App.layout.hasTab(win.first)) return win.fail("the chat that stays has a tab, the other has none");
                win.next("rs-stored");
                return;
            }
            if (!win.ready(2)) return win.later("both restored groups");
            // Left group: two tabs (the first pinned, the shown one a preview); right: one tab, focused.
            if (left.tabsModel.rowCount() !== 2 || right.tabsModel.rowCount() !== 1) return win.fail("the tabs come back: " + left.tabsModel.rowCount() + " and " + right.tabsModel.rowCount());
            if (left.page.chatModel.conversationId !== win.third) return win.fail("the left group shows its saved active tab");
            if (right.page.chatModel.conversationId !== win.second) return win.fail("the right group shows its chat");
            if (App.layout.focusedGroup !== right.groupId || win.activeChat !== right.page) return win.later("the saved focus comes back");
            if (!App.layout.hasTab(win.first) || App.layout.chatShown(win.first)) return win.fail("a hidden tab is a tab and not shown");
            if (Math.abs(left.width / (left.width + right.width) - 0.375) > 0.01) return win.later("the saved divider share is applied: " + left.width + " / " + right.width);
            win.quiet = 0;
            win.next("rs-quiet");
            return;
        case "rs-quiet":
            // Nothing moves the focus afterwards.
            if (App.layout.focusedGroup !== right.groupId) return win.fail("the focus stays put");
            if (++win.quiet < 25) return;
            win.next("rs-stored");
            return;
        case "rs-stored": {
            const saved = JSON.parse(App.layout.savedText());
            if (win.kase === "restoregone") {
                if (saved.groups.length !== 1) return win.later("the preference was corrected to one group: " + saved.groups.length);
                console.warn("PASS");
                Qt.exit(0);
                return;
            }
            if (saved.groups.length !== 2 || saved.groups[0].tabs.length !== 2 || saved.groups[1].tabs.length !== 1) return win.later("the preference holds the whole layout");
            // A change is written back: the first group's tab closes.
            App.layout.close(App.layout.tabOfChat(win.first));
            win.next("rs-closed");
            return;
        }
        case "rs-closed":
            if (JSON.parse(App.layout.savedText()).groups[0].tabs.length !== 1) return win.later("the closed tab is written");
            console.warn("PASS");
            Qt.exit(0);
            return;


        // ---- the grid mirrored in a right-to-left window ----
        case "ml-wait": {
            if (!win.ready(3)) return win.later("the three restored groups");
            win.LayoutMirroring.enabled = true;
            win.LayoutMirroring.childrenInherit = true;
            win.next("ml-check");
            return;
        }
        case "ml-check": {
            const vs3 = win.views();
            const wb = win.workbench;
            const d = win.divider();
            if (d === null || !win.stable(d)) return win.later("the divider at rest");
            if (!wb.gridMirrored) return win.later("the workbench is mirrored");
            const x0 = vs3[0].mapToItem(wb, 0, 0).x;
            const x1 = vs3[1].mapToItem(wb, 0, 0).x;
            const x2 = vs3[2].mapToItem(wb, 0, 0).x;
            if (Math.abs(x0 + vs3[0].width - wb.width) > 2) return win.later("the first group stands at the right edge: " + x0 + " + " + vs3[0].width + " of " + wb.width);
            if (Math.abs(x1) > 2 || Math.abs(x2) > 2) return win.later("the column of two stands at the left: " + x1 + ", " + x2);
            if (Math.abs(x1 + vs3[1].width - x0) > 2) return win.later("the column ends where the first group begins");
            const dx = d.mapToItem(wb, d.width / 2, 0).x;
            if (Math.abs(dx - x0) > 3) return win.later("the divider stands between them: " + dx + " vs " + x0);
            win.textBefore = App.layout.savedText();
            win.shareBefore = JSON.parse(win.textBefore).root.Split.parts[0][1];
            win.widthBefore = vs3[0].width;
            const at = d.mapToItem(win.contentItem, d.width / 2, d.height / 2);
            win.dgFrom = at;
            win.dgMove(at, Qt.NoButton);
            win.dgPress(at);
            // The pointer goes to the LEFT: the divider follows it, so the first group (at the right) grows.
            for (let i = 1; i <= 10; ++i) win.dgMove(Qt.point(at.x - 8 * i, at.y), Qt.LeftButton);
            win.next("ml-dragging");
            return;
        }
        case "ml-dragging":
            if (win.views()[0].width < win.widthBefore + 50) return win.later("the divider moved the pointer's way: " + win.views()[0].width + " from " + win.widthBefore);
            if (App.layout.savedText() !== win.textBefore) return win.fail("nothing is written while the drag goes on");
            win.dgRelease(Qt.point(win.dgFrom.x - 80, win.dgFrom.y));
            win.next("ml-released");
            return;
        case "ml-released": {
            if (App.layout.savedText() === win.textBefore) return win.later("the release writes the layout once");
            const share = JSON.parse(App.layout.savedText()).root.Split.parts[0][1];
            if (!(share > win.shareBefore)) return win.fail("the model's share of the first group grew: " + share + " from " + win.shareBefore);
            const vs3 = win.views();
            const wb = win.workbench;
            if (Math.abs(vs3[0].mapToItem(wb, 0, 0).x + vs3[0].width - wb.width) > 2) return win.fail("the first group still stands at the right edge");
            // A tab of the first group is dragged onto the first group's LEFT edge on screen.
            const t = win.tabOf(vs3[0], win.fourth);
            if (t === null) return win.later("the second tab of the first group");
            const from = t.mapToItem(win.contentItem, t.width * 0.3, t.height / 2);
            win.dgFrom = from;
            win.dgTo = vs3[0].mapToItem(win.contentItem, 10, vs3[0].height * 0.6);
            win.textBefore = App.layout.savedText();
            win.dgMove(from, Qt.NoButton);
            win.dgPress(from);
            win.dgMove(win.dgShift(from, 4, 0), Qt.LeftButton);
            win.dgMove(win.dgShift(from, 16, 2), Qt.LeftButton);
            win.next("ml-moved");
            return;
        }
        case "ml-moved":
            win.dgMove(win.dgTo, Qt.LeftButton);
            win.next("ml-over");
            return;
        case "ml-over": {
            const g0 = win.views()[0];
            const shade = win.find(g0, c => c.objectName === "dropShade");
            if (shade === null || !shade.visible) return win.later("the shade of the left half");
            if (shade.x > 1 || Math.abs(shade.width - g0.width / 2) > 2) return win.fail("the shade covers the pointer's left half: " + shade.x + " w " + shade.width);
            win.dgRelease(win.dgTo);
            win.next("ml-dropped");
            return;
        }
        case "ml-dropped": {
            if (win.views().length !== 4) return win.later("the dropped tab made a group");
            const wb = win.workbench;
            let made = null;
            let old = null;
            for (const v of win.views()) {
                if (win.tabOf(v, win.fourth) !== null) made = v;
                if (win.tabOf(v, win.first) !== null) old = v;
            }
            if (made === null || old === null || made === old) return win.later("the new group and the old one");
            const xm = made.mapToItem(wb, 0, 0).x;
            const xo = old.mapToItem(wb, 0, 0).x;
            if (!(xm + made.width <= xo + 2)) return win.fail("the new group stands left of the first on screen: " + xm + " w " + made.width + " vs " + xo);
            if (!(xm > 5)) return win.fail("the new group stands right of the column of two: " + xm);
            // The model's edge is the other one: the saved order is first, new (then the column).
            const ids = win.views().map(v => v.groupId);
            if (!(ids.indexOf(made.groupId) === ids.indexOf(old.groupId) + 1)) return win.fail("the model order is first, new: " + ids);
            console.warn("PASS");
            Qt.exit(0);
            return;
        }

        // ---- the forms: full, rail, narrow ----
        case "fm-wait":
            if (!win.ready(3)) return win.later("the three restored groups");
            if (win.formProblem("full") !== "") return win.later(win.formProblem("full"));
            if (App.layout.across !== 2) return win.fail("a row of [group, column of two] is two across: " + App.layout.across);
            if (win.rowChats(win.views()[0]).join() !== [win.first, win.fourth].join()) return win.fail("the first group's tabs: " + win.rowChats(win.views()[0]));
            win.click(win.area(win.views()[0].page), 10, 10);
            win.next("fm-type0");
            return;
        case "fm-type0":
            if (!win.typed(win.views()[0], Qt.Key_A)) return win.later("the first composer");
            win.click(win.area(win.views()[1].page), 10, 10);
            win.next("fm-type1");
            return;
        case "fm-type1":
            if (!win.typed(win.views()[1], Qt.Key_B)) return win.later("the second composer");
            win.click(win.area(win.views()[2].page), 10, 10);
            win.next("fm-type2");
            return;
        case "fm-type2":
            if (!win.typed(win.views()[2], Qt.Key_C)) return win.later("the third composer");
            if (win.drafts().join() !== "a,b,c") return win.fail("the drafts: " + win.drafts());
            win.saved0 = App.layout.savedText();
            win.focus0 = App.layout.focusedGroup;
            // full -> rail -> narrow -> rail -> full, then the rail again for the clicks.
            win.formSteps = [["rail", win.sideWidth + win.gu(52)], ["narrow", win.sideWidth + win.gu(30)], ["rail", win.sideWidth + win.gu(52)], ["full", 1500], ["rail", win.sideWidth + win.gu(52)]];
            win.fi = 0;
            win.next("fm-width");
            return;
        case "fm-width":
            win.width = Math.round(win.formSteps[win.fi][1]);
            win.next("fm-check");
            return;
        case "fm-check": {
            const form = win.formSteps[win.fi][0];
            const p = win.formProblem(form);
            if (p !== "") return p.indexOf("wait") === 0 ? win.later(p) : win.fail(p + " (" + form + ", " + win.width + " px)");
            if (win.drafts().join() !== "a,b,c") return win.later("the drafts stay in the form " + form + ": " + win.drafts());
            if (App.layout.across !== 2 || App.layout.groupCount !== 3) return win.fail("the layout is not changed by a form");
            if (form === "narrow" && win.focusedView().tabButtons.count !== 4) return win.later("the row of the narrow form");
            if (win.fi === 3) {
                // Back at the full form: the layout is the one that was saved before, the focus the same.
                if (App.layout.savedText() !== win.saved0) return win.fail("the saved layout changed:\n" + win.saved0 + "\n" + App.layout.savedText());
                if (App.layout.focusedGroup !== win.focus0) return win.fail("the focused group changed");
            }
            if (form === "rail") {
                // The rail: no search field or banner, rows with the avatar only; the name is the tooltip and the accessible name.
                if (win.lp().header.visible) return win.fail("the rail has no search field or banner");
                const row = win.listRow(win.lp().conversations, 0);
                if (row === null || row === undefined || !row.rail) return win.later("a rail row");
                if (row.Accessible.name !== Style.unmarked(row.title) || row.Accessible.name === "") return win.fail("the accessible name is the chat's name: " + row.Accessible.name);
                if (row.QQC2.ToolTip.text !== Style.plain(row.title) || row.QQC2.ToolTip.text === "") return win.fail("the tooltip is the chat's name: " + row.QQC2.ToolTip.text);
                if (row.width > win.lp().railWidth + 1) return win.fail("a rail row is as wide as the rail: " + row.width);
            }
            if (win.fi === 4) {
                win.next("fm-rail-click");
                return;
            }
            win.fi += 1;
            win.next("fm-width");
            return;
        }
        case "fm-rail-click": {
            // A real click on a rail row opens that chat as a preview in the focused group (no new group).
            const row = win.rowOfConversation(win.fifth);
            if (row === null) return win.later("the fifth chat's row");
            win.click(row, row.width / 2, row.height / 2);
            win.next("fm-rail-clicked");
            return;
        }
        case "fm-rail-clicked": {
            if (!App.layout.chatShown(win.fifth)) return win.later("the clicked chat is shown");
            const v = win.focusedView();
            if (App.layout.groupCount !== 3 || v === null || win.tabOf(v, win.fifth) === null || !win.tabOf(v, win.fifth).model.preview) return win.fail("a click on a rail row opens a preview tab in the focused group");
            // The keys: Down eight times from no row and Return open the chat of that row.
            win.lp().conversations.forceActiveFocus(Qt.TabFocusReason);
            win.lp().conversations.currentIndex = -1;
            for (let i = 0; i < 8; ++i) win.key(Qt.Key_Down, Qt.NoModifier);
            win.key(Qt.Key_Return, Qt.NoModifier);
            win.next("fm-rail-keys");
            return;
        }
        case "fm-rail-keys":
            if (!App.layout.chatShown(win.sixth)) return win.later("Return on a rail row opens its chat");
            if (App.layout.groupCount !== 3 || win.form !== "rail" || !win.lp().rail) return win.fail("still three groups in the rail form");
            console.warn("PASS");
            Qt.exit(0);
            return;

        // ---- the narrow form: one row of every tab ----
        case "nr-wait":
            if (App.layout.groupCount !== 3 || !win.started) return win.later("the three restored groups");
            if (win.form !== "narrow" || win.wideScreen) return win.fail("600 px is the narrow form: " + win.form);
            if (win.pageStack.lastItem !== win.lp()) return win.later("the list shows alone");
            win.next("nr-pick");
            return;
        case "nr-pick": {
            // A click on a list row shows the workbench with that chat.
            const row = win.rowOfConversation(win.third);
            if (row === null) return win.later("the third chat's row");
            win.click(row, row.width / 2, row.height / 2);
            win.next("nr-row");
            return;
        }
        case "nr-row": {
            if (!win.narrowReady() || App.timeline.conversationId !== win.third) return win.later("the workbench with the clicked chat");
            const v = win.focusedView();
            if (win.rowChats(v).join() !== [win.first, win.fourth, win.second, win.third].join()) return win.later("the row holds every tab in reading order: " + win.rowChats(v));
            if (win.listedViews().length !== 1) return win.fail("one group view is shown");
            const cur = win.tabOf(v, win.third);
            if (cur === null || !cur.shown || !cur.accent.visible) return win.fail("the current tab is the focused group's shown one, with the accent line");
            for (const c of [win.first, win.fourth, win.second]) {
                const t = win.tabOf(v, c);
                if (t === null || t.accent.visible || t.shown) return win.fail("the other tabs are not current (even the shown tab of another group)");
            }
            if (!v.backButton.visible || !v.drawerButton.visible) return win.fail("the drawer button and Back stand before the tabs");
            if (v.drawerButton.x >= v.backButton.x || v.backButton.x >= win.tabOf(v, win.first).mapToItem(v, 0, 0).x) return win.fail("the order is drawer button, Back, tabs");
            // The current tab is whole in the row, and the toolbar still has room for its overflow button.
            const t = win.tabOf(v, win.third);
            const at = t.mapToItem(v.tabBar, 0, 0);
            if (at.x < -1 || at.x + t.width > v.tabBar.width + 1) return win.later("the current tab is whole in view: " + at.x + " + " + t.width + " of " + v.tabBar.width);
            if (v.toolbar.width < v.overflowWidth - 1 || !v.toolbar.visible) return win.fail("the toolbar keeps room for its overflow button: " + v.toolbar.width);
            if (v.toolbar.mapToItem(v, 0, 0).x + v.toolbar.width > v.width + 1) return win.later("the toolbar is not pushed out of the group: x " + v.toolbar.mapToItem(v, 0, 0).x + " w " + v.toolbar.width + " group " + v.width + " tabs " + v.tabBar.width + "/" + v.tabBar.contentWidth + " lead " + v.leadWidth);
            win.snap("narrow-row");
            win.next("nr-other");
            return;
        }
        case "nr-other": {
            // A real click on the tab of ANOTHER group focuses that group and shows its chat.
            // The click waits for the tab whole in the row and at rest for three ticks: the narrow row's tabs settle over
            // ticks after the model switch and the row reveals the shown tab as they do, so a click at the first tick
            // under load went to the tab's old place (STRIKE 1, 2026-11-20, `ci --quick` at load 20: "never happened").
            const v = win.focusedView();
            const t = win.tabOf(v, win.second);
            if (t === null) return win.later("the tab of the second chat");
            const at = t.mapToItem(v.tabBar, 0, 0);
            if (at.x < -1 || at.x + t.width > v.tabBar.width + 1) return win.later("the second chat's tab whole in view: " + at.x + " + " + t.width + " of " + v.tabBar.width);
            if (!win.stable(t)) return win.later("the second chat's tab at rest");
            win.click(t, t.width / 3, t.height / 2);
            win.next("nr-other-done");
            return;
        }
        case "nr-other-done": {
            if (App.timeline.conversationId !== win.second) return win.later("the click shows the other group's chat (the tab stood at " + win.stableKey + ")");
            const v = win.focusedView();
            if (!win.narrowReady() || App.layout.tabOfChat(win.second) === 0 || App.timeline !== v.page.chatModel) return win.later("App.timeline follows the focused group's slot");
            if (!win.area(v.page).activeFocus) return win.later("the composer of the shown group has the keyboard");
            if (win.rowChats(v).join() !== [win.first, win.fourth, win.second, win.third].join()) return win.later("the row is the same one");
            if (!win.tabOf(v, win.second).shown || win.tabOf(v, win.third).shown) return win.later("the current tab moved");
            win.next("nr-keys");
            return;
        }
        case "nr-keys": {
            // L6a: the tab keys act on the focused group as in the wide form. Focus the group of two tabs by a click on its first tab.
            const v = win.focusedView();
            const t = win.tabOf(v, win.first);
            win.click(t, t.width / 3, t.height / 2);
            win.next("nr-keys-focus");
            return;
        }
        case "nr-keys-focus": {
            const rows = JSON.parse(App.layout.rowsOf(App.layout.focusedGroup));
            if (App.timeline.conversationId !== win.first || rows.length !== 2 || !win.narrowReady()) return win.later("the group of two tabs is focused, its first tab shown");
            if (!win.area(win.focusedView().page).activeFocus) return win.later("the composer has the keyboard");
            win.key(Qt.Key_PageDown, Qt.ControlModifier);
            win.next("nr-keys-next");
            return;
        }
        case "nr-keys-next": {
            const v = win.focusedView();
            if (App.timeline.conversationId !== win.fourth) return win.later("Ctrl+PgDn shows the next tab of the focused group: " + App.timeline.conversationId);
            if (!win.tabOf(v, win.fourth).shown || win.tabOf(v, win.first).shown || win.rowChats(v).join() !== [win.first, win.fourth, win.second, win.third].join()) return win.later("the one row follows: the fourth tab is the current one");
            if (!win.area(v.page).activeFocus) return win.later("the composer has the keyboard");
            win.next("nr-back");
            return;
        }
        case "nr-back": {
            win.click(win.focusedView().backButton, 10, 10);
            win.next("nr-back-done");
            return;
        }
        case "nr-back-done":
            if (win.pageStack.lastItem !== win.lp() || win.pageStack.currentIndex !== 0) return win.later("Back shows the list");
            {
                const row = win.rowOfConversation(win.third);
                if (row === null || !win.stable(row)) return win.later("the third chat's row, standing still");
                win.click(row, row.width / 2, row.height / 2);
            }
            win.next("nr-list-click");
            return;
        case "nr-list-click":
            if (!win.narrowReady() || App.timeline.conversationId !== win.third) return win.later("a click on a list row shows the workbench with that chat: conv " + App.timeline.conversationId + " want " + win.third + ", last " + win.pageStack.lastItem + ", depth " + win.pageStack.depth + ", focused " + App.layout.focusedGroup);
            win.next("nr-f6");
            return;
        case "nr-f6": {
            // F6 in reading order (the third group is the last): the list, the first group, the second, and back.
            const order = win.views().map(v => v.groupId);
            win.focusedView().page.timeline.rowList.forceActiveFocus(Qt.TabFocusReason);
            win.key(Qt.Key_F6, Qt.NoModifier);
            if (win.pageStack.lastItem !== win.lp()) return win.fail("F6 from the last group shows the list");
            if (!win.lp().conversations.activeFocus) return win.later("the list has the keyboard");
            win.key(Qt.Key_F6, Qt.NoModifier);
            if (App.layout.focusedGroup !== order[0]) return win.fail("F6 from the list reaches the first group");
            win.next("nr-f6-first");
            return;
        }
        case "nr-f6-first": {
            const order = win.views().map(v => v.groupId);
            if (!win.narrowReady() || win.pageStack.lastItem !== win.workbench) return win.later("the first group shows");
            if (!win.focusedView().page.timeline.rowList.activeFocus) return win.later("its timeline has the keyboard");
            win.key(Qt.Key_F6, Qt.NoModifier);
            if (App.layout.focusedGroup !== order[1]) return win.fail("F6 reaches the next group in reading order");
            win.next("nr-f6-second");
            return;
        }
        case "nr-f6-second": {
            const order = win.views().map(v => v.groupId);
            if (!win.narrowReady() || !win.focusedView().page.timeline.rowList.activeFocus) return win.later("the second group shows with the keyboard");
            win.key(Qt.Key_F6, Qt.ShiftModifier);
            if (App.layout.focusedGroup !== order[0]) return win.fail("Shift+F6 goes back a group");
            win.next("nr-f6-back");
            return;
        }
        case "nr-f6-back":
            if (!win.narrowReady() || !win.focusedView().page.timeline.rowList.activeFocus) return win.later("the first group shows again");
            win.key(Qt.Key_F6, Qt.ShiftModifier);
            win.next("nr-drawer");
            return;
        case "nr-drawer": {
            if (win.pageStack.lastItem !== win.lp()) return win.later("Shift+F6 from the first group shows the list");
            win.openConversation(win.third);
            win.next("nr-drawer-ready");
            return;
        }
        case "nr-drawer-ready": {
            if (!win.narrowReady() || App.timeline.conversationId !== win.third) return win.later("the workbench with the third chat");
            const v = win.focusedView();
            const b = v.drawerButton;
            const words = win.globalDrawer.handleClosedToolTip;
            if (words === "" || b.Accessible.name !== words || b.QQC2.ToolTip.text !== words) return win.fail("the drawer button says the handle's words: '" + b.Accessible.name + "' / '" + b.QQC2.ToolTip.text + "' / '" + words + "'");
            if ((b.focusPolicy & Qt.TabFocus) === 0) return win.fail("the drawer button is a Tab stop");
            // Shift+Tab from the tab row reaches it (the Back button stands between).
            win.tabOf(v, win.third).forceActiveFocus(Qt.BacktabFocusReason);
            let presses = 0;
            while (win.activeFocusItem !== b && presses < 6) {
                win.key(Qt.Key_Backtab, Qt.ShiftModifier);
                presses += 1;
            }
            if (win.activeFocusItem !== b) return win.fail("Shift+Tab from the tab row never reaches the drawer button (focus: " + win.activeFocusItem + ")");
            win.click(b, b.width / 2, b.height / 2);
            win.next("nr-drawer-open");
            return;
        }
        case "nr-drawer-open":
            if (!win.globalDrawer.drawerOpen) return win.later("a click on the drawer button opens the drawer");
            win.globalDrawer.close();
            win.next("nr-drawer-closed");
            return;
        case "nr-drawer-closed":
            if (win.globalDrawer.drawerOpen) return win.later("the drawer closed");
            win.next("nr-close");
            return;
        case "nr-close": {
            // The close button of the current tab keeps the workbench and shows the tab that becomes active.
            const v = win.focusedView();
            const t = win.tabOf(v, win.third);
            if (t === null) return win.later("the third tab");
            const close = win.find(t, c => c.objectName === "tabClose");
            win.click(close, close.width / 2, close.height / 2);
            win.next("nr-closed");
            return;
        }
        case "nr-closed": {
            if (App.layout.groupCount !== 2) return win.later("the group went with its last tab");
            if (!win.narrowReady() || win.pageStack.lastItem !== win.workbench) return win.later("the workbench stays");
            const v = win.focusedView();
            if (win.rowChats(v).join() !== [win.first, win.fourth, win.second].join() || App.timeline !== v.page.chatModel) return win.later("the row without it: " + win.rowChats(v));
            if (!win.area(v.page).activeFocus) return win.later("the composer of the tab that becomes active has the keyboard");
            win.next("nr-all");
            return;
        }
        case "nr-all": {
            // Close every tab: the workbench stays while one is left, the last one shows the list with the keyboard.
            if (App.layout.allTabs.count > 0) {
                if (!win.narrowReady()) return win.later("a tab shows");
                const v = win.focusedView();
                const cur = win.find(v, t => t.objectName.indexOf("tab-") === 0 && t.shown === true);
                if (cur === null) return win.later("the current tab");
                const close = win.find(cur, c => c.objectName === "tabClose");
                win.click(close, close.width / 2, close.height / 2);
                win.next("nr-all-wait");
                return;
            }
            return win.fail("no tab left to close");
        }
        case "nr-all-wait":
            if (App.layout.allTabs.count > 0) {
                if (win.pageStack.lastItem !== win.workbench) return win.fail("the workbench stays while a tab is left");
                win.next("nr-all");
                return;
            }
            if (win.pageStack.lastItem !== win.lp()) return win.later("the last tab closed: the list shows");
            if (!win.lp().conversations.activeFocus) return win.later("the list has the keyboard");
            console.warn("PASS");
            Qt.exit(0);
            return;

        // ---- a narrow start, then the window widened ----
        case "nw-wait":
            if (App.layout.groupCount !== 3 || !win.started) return win.later("the three restored groups");
            if (win.form !== "narrow") return win.fail("600 px is the narrow form: " + win.form);
            win.saved0 = App.layout.savedText();
            win.focus0 = App.layout.focusedGroup;
            win.openConversation(win.second);
            win.next("nw-open");
            return;
        case "nw-open":
            if (!win.narrowReady() || App.timeline.conversationId !== win.second) return win.later("the workbench with the second chat");
            win.saved0 = App.layout.savedText();
            win.focus0 = App.layout.focusedGroup;
            win.width = 1500;
            win.next("nw-wide");
            return;
        case "nw-wide": {
            const p = win.formProblem("full");
            if (p !== "") return p.indexOf("wait") === 0 ? win.later(p) : win.fail(p);
            if (!win.ready(3)) return win.later("every group shows its chat");
            if (App.layout.savedText() !== win.saved0 || App.layout.focusedGroup !== win.focus0) return win.fail("the layout is the one that was saved");
            const vs = win.views();
            if (!(vs[0].x < vs[1].x && vs[1].x === vs[2].x && vs[1].y < vs[2].y)) return win.fail("the grid is back: " + vs.map(v => v.x + "," + v.y).join(" "));
            if (win.accentOf(win.focusedView()) === null) return win.fail("the focused group has its accent line");
            console.warn("PASS");
            Qt.exit(0);
            return;
        }

        // ---- messages dragged to the other group stage a forward there ----
        case "dg-open":
            if (App.timeline.conversationId !== win.first || win.chatPage === null || App.timeline.count === 0 || App.timeline.loading) return win.later("the first chat");
            App.layout.openChat(win.second, false, "beside");
            win.next("dg-split");
            return;
        case "dg-split": {
            if (!win.ready(2)) return win.later("both groups");
            if (win.messageDragItem === null || win.messageDragItem.dragging) return win.later("the carrier, no drag at the start");
            const from = win.dgPoint(left.page);
            if (from === null) return win.later("a message of the first chat that can be dragged");
            win.dgFrom = from;
            win.dgTaken = win.messageDragItem.taken;
            win.dgMissed = win.messageDragItem.missed;
            win.dgNewest = win.newestMessage(right.page);
            if (right.page.composerModel.forwardOf(win.second).count !== undefined) return win.fail("nothing is staged into the second chat yet");
            win.dgMove(from.at, Qt.NoButton);
            win.next("dg-hovered");
            return;
        }
        case "dg-hovered":
            if (left.page.timeline.dragFrom !== win.dgFrom.id) return win.later("the hover names the message under the pointer: " + left.page.timeline.dragFrom);
            win.dgPress(win.dgFrom.at);
            win.next("dg-pressed");
            return;
        case "dg-pressed":
            // A press on the other group's timeline focuses it.
            if (App.layout.focusedGroup !== left.groupId) return win.later("the press focuses the first group");
            win.dgMove(win.dgShift(win.dgFrom.at, 2, 0), Qt.LeftButton);
            if (win.messageDragItem.dragging) return win.fail("a move under the drag distance starts no drag");
            win.dgMove(win.dgShift(win.dgFrom.at, 30, 0), Qt.LeftButton);
            win.next("dg-dragging");
            return;
        case "dg-dragging": {
            const d = win.messageDragItem;
            if (!d.dragging) return win.fail("a move past the drag distance starts the drag");
            if (d.fromPane !== left.slot || d.fromConversation !== win.first || d.messages.length !== 1 || d.messages[0] !== String(win.dgFrom.id)) return win.fail("the drag carries the pressed message of the first chat");
            const card = win.find(d, i => i.objectName === "messageDragCard");
            if (card === null || !card.visible) return win.fail("the card beside the pointer shows");
            const target = win.dgCentre(right.page);
            win.dgMove(Qt.point((win.dgFrom.at.x + target.x) / 2, (win.dgFrom.at.y + target.y) / 2), Qt.LeftButton);
            win.dgMove(target, Qt.LeftButton);
            win.next("dg-over");
            return;
        }
        case "dg-over": {
            const drop = win.find(right.page, i => i.objectName === "forwardDrop");
            if (drop === null || !drop.containsDrag) return win.later("the second chat's drop area holds the drag");
            if (win.find(left.page, i => i.objectName === "forwardDrop").containsDrag) return win.fail("the first chat's drop area does not");
            win.snap("drag-over");
            win.dgRelease(win.dgCentre(right.page));
            win.next("dg-dropped");
            return;
        }
        case "dg-dropped": {
            const d = win.messageDragItem;
            if (d.dragging || d.taken !== win.dgTaken + 1) return win.later("the second chat takes the drop");
            if (d.missed !== win.dgMissed) return win.fail("a drop that was taken is not missed");
            if (right.page.composerModel.forwardOf(win.second).count !== 1) return win.fail("one message is staged into the second chat");
            if (left.page.composerModel.forwardOf(win.first).count !== undefined) return win.fail("nothing is staged into the first chat");
            if (!right.page.composer.forwarding || !right.page.composer.forwardCard.visible) return win.later("the second chat's composer shows the card");
            if (App.layout.focusedGroup !== right.groupId) return win.later("the drop focuses the second group");
            if (!win.area(right.page).activeFocus) return win.later("the second chat's text area has the keyboard");
            if (win.newestMessage(right.page) !== win.dgNewest) return win.fail("the drop sends nothing");
            win.snap("drag-dropped");
            win.next("dg-text");
            return;
        }
        case "dg-text": {
            // A press on a message's text selects text: no drag.
            const t = win.dgTextItem(left.page);
            if (t === null) return win.later("a text in the first chat");
            win.dgText = t;
            win.dgTaken = win.messageDragItem.taken;
            win.dgMissed = win.messageDragItem.missed;
            const r = t.positionToRectangle(0);
            const at = t.mapToItem(win.contentItem, r.x + 3, r.y + r.height / 2);
            win.dgFrom = { id: 0, at: at };
            win.dgMove(at, Qt.NoButton);
            win.next("dg-text-hovered");
            return;
        }
        case "dg-text-hovered":
            if (left.page.timeline.dragFrom !== 0) return win.later("the hover on text offers no drag: " + left.page.timeline.dragFrom);
            win.dgPress(win.dgFrom.at);
            win.dgMove(win.dgShift(win.dgFrom.at, 2, 0), Qt.LeftButton);
            win.dgMove(win.dgShift(win.dgFrom.at, 30, 0), Qt.LeftButton);
            win.dgMove(win.dgShift(win.dgFrom.at, 60, 0), Qt.LeftButton);
            if (win.messageDragItem.dragging) return win.fail("a drag on text starts no message drag");
            win.dgRelease(win.dgShift(win.dgFrom.at, 60, 0));
            win.next("dg-text-done");
            return;
        case "dg-text-done": {
            const d = win.messageDragItem;
            if (d.dragging || d.taken !== win.dgTaken || d.missed !== win.dgMissed) return win.fail("a drag on text carries nothing");
            if (win.dgText.selectedText.length === 0) return win.fail("a drag on text selects it");
            if (right.page.composerModel.forwardOf(win.second).count !== 1) return win.fail("the staged forward stays as it was");
            const from = win.dgPoint(left.page);
            if (from === null) return win.later("a message of the first chat that can be dragged");
            win.dgFrom = from;
            win.dgMove(from.at, Qt.NoButton);
            win.next("dg-same-hovered");
            return;
        }
        case "dg-same-hovered":
            if (left.page.timeline.dragFrom !== win.dgFrom.id) return win.later("the hover names the message under the pointer");
            win.dgPress(win.dgFrom.at);
            win.dgMove(win.dgShift(win.dgFrom.at, 2, 0), Qt.LeftButton);
            win.dgMove(win.dgShift(win.dgFrom.at, 30, 0), Qt.LeftButton);
            win.dgMove(win.dgShift(win.dgFrom.at, 50, 0), Qt.LeftButton);
            if (!win.messageDragItem.dragging) return win.fail("a move past the drag distance starts the drag");
            if (win.find(left.page, i => i.objectName === "forwardDrop").containsDrag) return win.fail("the chat a drag comes from does not take it");
            win.dgRelease(win.dgShift(win.dgFrom.at, 50, 0));
            win.next("dg-same-done");
            return;
        case "dg-same-done": {
            const d = win.messageDragItem;
            if (d.dragging || d.missed !== win.dgMissed + 1) return win.later("the drag ends missed");
            if (d.taken !== win.dgTaken) return win.fail("a drop on its own chat is not taken");
            if (left.page.composerModel.forwardOf(win.first).count !== undefined) return win.fail("nothing is staged into the first chat");
            // A selection: a drag of a selected message carries every selected message.
            right.page.composerModel.dropForward(win.second);
            const ids = win.dgTwo(left.page);
            if (ids.length !== 2) return win.later("two messages of the first chat that can be forwarded");
            win.dgIds = ids;
            left.page.chatModel.selectStart(ids[0]);
            left.page.chatModel.selectToggle(ids[1]);
            win.next("dg-selected");
            return;
        }
        case "dg-selected": {
            if (!left.page.chatModel.selecting || left.page.chatModel.selectedCount !== 2) return win.later("two messages selected");
            if (right.page.composerModel.forwardOf(win.second).count !== undefined) return win.later("the staged forward dropped");
            const d = left.page.timeline.delegateFor(win.dgIds[0]);
            if (d === null) return win.later("the selected row");
            const view = left.page.timeline;
            const v = d.mapToItem(view, d.width / 2, d.height / 2);
            if (v.y < 10 || v.y > view.height - 10) return win.fail("the selected row stays in view");
            win.dgTaken = win.messageDragItem.taken;
            win.dgMissed = win.messageDragItem.missed;
            win.dgFrom = { id: win.dgIds[0], at: d.mapToItem(win.contentItem, d.width / 2, d.height / 2) };
            win.dgPress(win.dgFrom.at);
            win.dgMove(win.dgShift(win.dgFrom.at, 2, 0), Qt.LeftButton);
            if (win.messageDragItem.dragging) return win.fail("a move under the drag distance starts no drag");
            win.dgMove(win.dgShift(win.dgFrom.at, 30, 0), Qt.LeftButton);
            win.next("dg-sel-dragging");
            return;
        }
        case "dg-sel-dragging": {
            const d = win.messageDragItem;
            if (!d.dragging) return win.fail("a drag of a selected message starts");
            if (d.messages.length !== 2 || d.messages.indexOf(String(win.dgIds[0])) < 0 || d.messages.indexOf(String(win.dgIds[1])) < 0) return win.fail("the drag carries both selected messages");
            const target = win.dgCentre(right.page);
            win.dgMove(Qt.point((win.dgFrom.at.x + target.x) / 2, (win.dgFrom.at.y + target.y) / 2), Qt.LeftButton);
            win.dgMove(target, Qt.LeftButton);
            win.next("dg-sel-over");
            return;
        }
        case "dg-sel-over":
            if (!win.find(right.page, i => i.objectName === "forwardDrop").containsDrag) return win.later("the second chat's drop area holds the drag");
            win.dgRelease(win.dgCentre(right.page));
            win.next("dg-sel-dropped");
            return;
        case "dg-sel-dropped":
            if (win.messageDragItem.dragging || win.messageDragItem.taken !== win.dgTaken + 1) return win.later("the second chat takes the drop");
            if (right.page.composerModel.forwardOf(win.second).count !== 2) return win.fail("both messages are staged into the second chat");
            if (left.page.chatModel.selecting) return win.fail("the drop ends the selection it carried");
            if (App.layout.focusedGroup !== right.groupId) return win.later("the drop focuses the second group");
            // With one group no drag starts.
            App.layout.close(App.layout.tabOfChat(win.second));
            win.next("dg-closed");
            return;
        case "dg-closed": {
            if (App.layout.groupCount !== 1) return win.later("the second group closed");
            const page = win.chatPage;
            if (page === null || page.timeline.rowList.count === 0) return win.later("the first chat");
            const from = win.dgPoint(page);
            if (from === null) return win.later("a message of the first chat");
            win.dgFrom = from;
            win.dgTaken = win.messageDragItem.taken;
            win.dgMissed = win.messageDragItem.missed;
            win.dgMove(from.at, Qt.NoButton);
            win.next("dg-off");
            return;
        }
        case "dg-off":
            win.dgPress(win.dgFrom.at);
            win.dgMove(win.dgShift(win.dgFrom.at, 2, 0), Qt.LeftButton);
            win.dgMove(win.dgShift(win.dgFrom.at, 30, 0), Qt.LeftButton);
            win.dgMove(win.dgShift(win.dgFrom.at, 50, 0), Qt.LeftButton);
            if (win.messageDragItem.dragging) return win.fail("no drag starts with one group");
            win.dgRelease(win.dgShift(win.dgFrom.at, 50, 0));
            win.next("dg-off-done");
            return;
        case "dg-off-done":
            if (win.messageDragItem.dragging || win.messageDragItem.taken !== win.dgTaken || win.messageDragItem.missed !== win.dgMissed) return win.fail("nothing is carried with one group");
            console.warn("PASS");
            Qt.exit(0);
            return;
        }
    }

    Timer {
        interval: 120000
        running: true
        onTriggered: win.fail("timeout")
    }
}
"##;

/// The saved layout a restore case stores: ids 1001 .. 1003 stand for rows 1 .. 3 of the list
/// (`ROW<n>` in the text), 999_999 for a chat that does not exist.
fn seed(case: &str, handle: &kourier_app::AppHandle) -> Option<String> {
    let chat = |n: i64| TabKind::Chat(ConversationId(n));
    let first = |l: &Layout| l.reading_order()[0];
    match case {
        // Left group: row 1 pinned, row 3 as its shown preview tab; right group: row 2, focused;
        // the divider at 0.375.
        "restore" => {
            let mut l = Layout::default();
            l.open(chat(1001), How::Pinned, At::Focused);
            l.open(chat(1003), How::Preview, At::Focused);
            l.open(chat(1002), How::Pinned, At::Beside);
            l.resize(
                &DividerId {
                    path: Vec::new(),
                    before: 0,
                },
                0.375,
            );
            Some(
                l.to_saved()
                    .replace("1001", "ROW1")
                    .replace("1002", "ROW2")
                    .replace("1003", "ROW3"),
            )
        }
        // The left group's chats are gone: only the right group comes back.
        "restoregone" => {
            let mut l = Layout::default();
            l.open(chat(999_999), How::Pinned, At::Focused);
            l.open(chat(999_998), How::Pinned, At::Group(first(&l)));
            l.open(chat(1002), How::Pinned, At::Beside);
            Some(l.to_saved().replace("1002", "ROW2"))
        }
        // The grid of the forms: [row 1, row 4] | [row 2 over row 3], the last group focused.
        "forms" | "narrow" | "narrowwide" | "rtl" => {
            let mut l = Layout::default();
            l.open(chat(1001), How::Pinned, At::Focused);
            l.open(chat(1004), How::Pinned, At::Group(first(&l)));
            l.open(chat(1002), How::Pinned, At::Beside);
            let second = l.reading_order()[1];
            l.open(chat(1003), How::Pinned, At::Edge(second, Edge4::Bottom));
            Some(
                l.to_saved()
                    .replace("1001", "ROW1")
                    .replace("1002", "ROW2")
                    .replace("1003", "ROW3")
                    .replace("1004", "ROW4"),
            )
        }
        // Left group: row 1; right group: row 2, Settings (shown, focused), row 3.
        "restoresettings" => {
            let mut l = Layout::default();
            l.open(chat(1001), How::Pinned, At::Focused);
            l.open(chat(1002), How::Pinned, At::Beside);
            l.open(chat(1003), How::Pinned, At::Focused);
            let (g, t2) = l.find_kind(&chat(1002)).expect("tab 2");
            let _ = l.activate(t2);
            l.open(TabKind::Settings, How::Pinned, At::Group(g));
            Some(
                l.to_saved()
                    .replace("1001", "ROW1")
                    .replace("1002", "ROW2")
                    .replace("1003", "ROW3"),
            )
        }
        // Group 1: the person's chat, her page (its origin, shown); group 2: another chat. Real ids.
        "restoreperson" => {
            let (conv, account, user) = fixture_person(handle);
            let mut l = Layout::default();
            l.open(chat(conv.0), How::Pinned, At::Focused);
            l.open_details(TabKind::Person { account, user }, Some(conv));
            l.open(chat(1002), How::Pinned, At::Beside);
            let g = l.reading_order()[0];
            let _ = l.focus(g);
            Some(l.to_saved().replace("1002", "ROW2"))
        }
        // Group 1: a chat, then a group page of another chat (no origin tab before it); group 2: another chat.
        "restoregroup" => {
            let group = handle
                .fixture()
                .and_then(|f| f.group_conversation)
                .expect("the group");
            let mut l = Layout::default();
            l.open(chat(1001), How::Pinned, At::Focused);
            l.open(TabKind::GroupPage(group), How::Pinned, At::Focused);
            l.open(chat(1002), How::Pinned, At::Beside);
            let g = l.reading_order()[0];
            let _ = l.focus(g);
            Some(l.to_saved().replace("1001", "ROW1").replace("1002", "ROW2"))
        }
        // Two groups for the divider.
        "drag" => {
            let mut l = Layout::default();
            l.open(chat(1001), How::Pinned, At::Focused);
            l.open(chat(1002), How::Pinned, At::Beside);
            Some(l.to_saved().replace("1001", "ROW1").replace("1002", "ROW2"))
        }
        _ => None,
    }
}

/// The fixture person's 1:1 chat, her account and her id (the chat's peer).
#[allow(clippy::disallowed_methods)] // The test's main thread, not the Qt thread.
fn fixture_person(
    handle: &kourier_app::AppHandle,
) -> (
    ConversationId,
    kourier_model::AccountId,
    kourier_model::UserId,
) {
    let conv = handle
        .fixture()
        .and_then(|f| f.person_conversation)
        .expect("the person's chat");
    let Ok(kourier_app::facade::QueryData::Conversation(Some(detail))) = handle
        .runtime()
        .block_on(handle.query(kourier_app::facade::Query::Conversation(conv)))
    else {
        panic!("her chat");
    };
    let user = detail.row.peer.clone().expect("her chat's person");
    (conv, detail.row.account, user)
}

/// Runs one case in this process: its window, its script; returns the exit code.
fn run(case: &str) -> i32 {
    let script_for = |person: i64| {
        SCRIPT
            .replace("DET_PERSON", &person.to_string())
            .replace("LAYOUT_CASE", case)
            .replace(
                "LAYOUT_WIDTH",
                if matches!(case, "narrow" | "narrowwide") {
                    "600"
                } else {
                    "1500"
                },
            )
            .replace(
                "LAYOUT_SHOTS",
                &std::env::var("KOURIER_LAYOUT_WIN_SHOTS").unwrap_or_default(),
            )
    };
    let app = App::start(StartOptions {
        launch: Launch::Fixture(FixtureOptions {
            messages_per_conversation: 20,
            group_members: if case == "restoregroup" { 12 } else { 0 },
            ..FixtureOptions::default()
        }),
        ..StartOptions::default()
    })
    .expect("start the app");
    let handle = app.handle();
    let script = script_for(
        handle
            .fixture()
            .and_then(|f| f.person_conversation)
            .map_or(0, |c| c.0),
    );

    cxx_qt::init_crate!(kourier_qt);
    kourier_qt::set_context(UiContext {
        app: handle.clone(),
    });
    kourier_qt::set_options(UiOptions {
        restore_seed: seed(case, &handle),
        ..UiOptions::default()
    });
    let mut qt = QGuiApplication::new();

    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        kourier_qt::install_image_provider(engine.as_mut());
        engine.load_data(
            &QByteArray::from(script.as_str()),
            &QUrl::from("qrc:/qt/qml/app/kourier/qml/layout_win_ui_test.qml"),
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
    support::answer_list("layout_win_ui");
    // This test shows a window: always offscreen, whatever the session's platform is.
    // SAFETY: single-threaded test binary, before the app and Qt start.
    unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    // What the script says when it fails must reach the test's output.
    // SAFETY: as above.
    unsafe { std::env::set_var("QT_FORCE_STDERR_LOGGING", "1") };
    if let Ok(case) = std::env::var("KOURIER_LAYOUT_WIN_CASE") {
        std::process::exit(run(&case));
    }
    // The parent: each case in a child of its own, whose stderr is read for script errors.
    let exe = std::env::current_exe().expect("the test binary");
    let only = std::env::var("KOURIER_LAYOUT_WIN_ONLY").unwrap_or_default();
    let mut failed = 0;
    for case in [
        "wide",
        "chooser",
        "drag",
        "restore",
        "restoregone",
        "restoresettings",
        "restoreperson",
        "restoregroup",
        "dragmsg",
        "forms",
        "narrow",
        "narrowwide",
        "rtl",
    ] {
        if !only.is_empty() && !only.split(',').any(|c| c == case) {
            continue;
        }
        let out = Command::new(&exe)
            .env("KOURIER_LAYOUT_WIN_CASE", case)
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
            println!("the groups in the main window: {case} ... ok");
        } else {
            println!(
                "the groups in the main window: {case} ... FAILED ({})",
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
