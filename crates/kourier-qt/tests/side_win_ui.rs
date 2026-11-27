//! The strip of views and the side area in the real main window (L6b): strip | side area | workbench over the real
//! core on the fake network, offscreen, `harness = false`, real mouse and key events (`TestEvent`), one child process
//! per case:
//!
//! - `strip`: the buttons Chats, Archive, Search, Accounts (top) and Add Account, Settings (bottom) have a tooltip and
//!   an accessible name; exactly one view is checked; a click on Archive shows the archive view, on Search focuses the
//!   field; a click on the CHECKED view hides the side area (none checked, the grid takes the room, the form is
//!   recomputed) and Ctrl+B shows it again; the strip is ONE Tab stop (the checked button) and Up and Down move
//!   between its buttons;
//! - `accounts`: three accounts: the Accounts view lists them by name; a plain click on one shows its chats alone and
//!   checks Chats; Ctrl+click adds another and stays in Accounts; the last shown account cannot be taken out (the rule
//!   and its tooltip text);
//! - `width` (and `width-again`, a second start of the same profile): a real drag of the divider changes the side width
//!   and the groups' geometry, the arrow keys move it by a grid unit, a double click puts back the default; the width,
//!   the view and `shown` come back after a restart (the saved layout of the first start is the seed of the second);
//! - `rail-overlay`: a window that holds only the rail and two groups: Search opens the overlay at its full width over the
//!   grid, the grid has not moved; Escape closes it, the rail and Chats come back; the same for Accounts, closed by a
//!   click outside;
//! - `right` (and `right-again`, a restart of the same profile): a click on the menu entry "Move to Right Edge" (right click
//!   on a strip button) moves the strip and the side area to the window's right edge: the strip's right edge is the
//!   window's, the side area and the divider stand left of it, the groups at the left; a real drag of the divider to the
//!   LEFT widens the side area; Ctrl+B hides and shows it; F6's stops are the groups first, the side area last; the edge
//!   comes back after a restart;
//! - `right-rtl`: the same profile started in a Hebrew locale (the app's direction is right-to-left, as the matrix's
//!   `rtl` look): the default edge is drawn at the visual right and the entry says "Move to Left Edge"; the click moves
//!   the strip to the visual left and the entry then says "Move to Right Edge";
//! - `right-overlay`: a rail-sized window with the area at the right: Search opens the overlay from the right edge, over
//!   the grid, which has not moved; a click outside closes it;
//! - `settings-edge`: Settings' "Chat list position" choice moves the area to the right and reflects a menu move back;
//! - `narrow`: the narrow form has no strip; the drawer button opens the drawer with the accounts.
//!
//! `KOURIER_SIDE_WIN_ONLY=a,b` picks cases. The parent fails on a script error.

mod support;

use std::process::Command;

use cxx_qt_lib::{QByteArray, QGuiApplication, QQmlApplicationEngine, QUrl};
use kourier_app::{App, FixtureOptions, Launch, StartOptions};
use kourier_qt::{UiContext, UiOptions};

const SCRIPT: &str = r##"
import QtQuick
import QtQml
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import app.kourier

MainWindow {
    id: win

    width: WIN_WIDTH
    height: 800
    visible: true

    readonly property string kase: "SIDE_CASE"
    property string step: "start"
    property int waits: 0
    property var ev: null
    property bool busy: false
    property real mark: 0
    property real mark2: 0
    property int stays: 0
    property var saved: ({})
    property string menuEntryText: ""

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
    function gu(n: real): real {
        return Kirigami.Units.gridUnit * n;
    }
    function key(k: int): void {
        if (!win.ev.keyClick(k, Qt.NoModifier, -1)) win.fail("the key event was not delivered");
    }
    function keyWith(k: int, modifiers: int): void {
        if (!win.ev.keyClick(k, modifiers, -1)) win.fail("the key event was not delivered");
    }
    function clickWith(item: Item, x: real, y: real, mods: int): void {
        const p = item.mapToItem(win.contentItem, x, y);
        if (!win.ev.mouseClick(win.contentItem, p.x, p.y, Qt.LeftButton, mods, -1)) win.fail("the mouse event was not delivered");
    }
    function click(item: Item): void {
        win.clickWith(item, item.width / 2, item.height / 2, Qt.NoModifier);
    }
    function find(root: Item, pred: var): Item {
        if (root === null || root === undefined) return null;
        if (pred(root)) return root;
        for (const child of root.children) {
            const hit = win.find(child, pred);
            if (hit) return hit;
        }
        return null;
    }
    function named(name: string): Item {
        return win.find(win.contentItem, c => c.objectName === name);
    }
    function strip(): Item {
        return win.named("sideStrip");
    }
    function btn(name: string): Item {
        return win.strip().viewButton(name) ?? win.named("side-" + name);
    }
    function checked(): var {
        return win.strip().buttonList().filter(b => b.checked).map(b => b.objectName);
    }
    function lp(): Item {
        return win.pageStack.get(win.listIndex());
    }
    function rightClick(item: Item): void {
        const p = item.mapToItem(win.contentItem, item.width / 2, item.height / 2);
        if (!win.ev.mouseClick(win.contentItem, p.x, p.y, Qt.RightButton, Qt.NoModifier, -1)) win.fail("the mouse event was not delivered");
    }
    function lx(item: Item): real {
        return item.mapToItem(win.contentItem, 0, 0).x;
    }
    // The strip stands at the window's right edge, the list last in the stack, the groups before it.
    function atRightEdge(): bool {
        const st = win.strip();
        if (Math.abs(win.lx(st) + st.width - win.contentItem.width) > 2) return false;
        return win.listIndex() === win.pageStack.depth - 1 && win.lx(win.lp()) + win.lp().width <= win.lx(st) + 2;
    }
    function atLeftEdge(): bool {
        return Math.abs(win.lx(win.strip())) <= 2 && win.listIndex() === 0;
    }
    function menuEntry(): Item {
        return win.strip().menu.itemAt(0);
    }
    function benchX(): real {
        return win.workbench.mapToItem(win.contentItem, 0, 0).x;
    }
    function benchW(): real {
        return win.workbench.width;
    }
    // The grid's own left edge and right edge (the page may be moved under an overlay, its content is not).
    function gridX(): real {
        return win.workbench.groups.itemAt(0).mapToItem(win.contentItem, 0, 0).x;
    }
    function gridRight(): real {
        const g = win.workbench.groups;
        let r = 0;
        for (let i = 0; i < g.count; ++i) r = Math.max(r, g.itemAt(i).mapToItem(win.contentItem, g.itemAt(i).width, 0).x);
        return r;
    }
    function ready(n: int): bool {
        if (win.workbench === null || App.layout.groupCount !== n) return false;
        const g = win.workbench.groups;
        for (let i = 0; i < g.count; ++i) {
            const v = g.itemAt(i);
            if (v === null || !v.page.open || v.page.chatModel.count <= 0 || v.page.chatModel.loading) return false;
        }
        return true;
    }
    function begin(): bool {
        if (!win.started || !App.hasAccounts || App.conversationAt(3) === 0) return false;
        win.ev = Qt.createQmlObject("import QtTest\nTestEvent {}", win.contentItem, "side_win_ui_events.qml");
        return true;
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
        switch (win.step) {
        case "start":
            if (!win.begin()) return win.later("the list");
            if (win.kase === "narrow") {
                win.next("nw-check");
            } else if (win.kase === "width-again") {
                win.next("wa-check");
            } else if (win.kase === "right-again") {
                win.next("ra-check");
            } else if (win.kase === "accounts") {
                win.next("ac-start");
            } else {
                win.openConversation(App.conversationAt(0));
                win.next(win.kase === "strip" ? "st-open" : win.kase === "width" ? "wd-open" : win.kase === "right" || win.kase === "right-rtl" ? "rt-open" : win.kase === "settings-edge" ? "se-open" : "ro-open");
            }
            return;

        // ---- strip ----
        case "st-open": {
            if (!win.ready(1)) return win.later("the chat");
            if (win.form !== "full") return win.fail("the form is " + win.form);
            const names = ["chats", "archive", "search", "accounts", "add-account", "settings"];
            for (const n of names) {
                const b = win.named("side-" + n);
                if (b === null) return win.fail("no button " + n);
                if (!b.visible) return win.fail("button " + n + " is not shown");
                if (b.Accessible.name === "" || b.QQC2.ToolTip.text === "") return win.fail("button " + n + " lacks a name or a tooltip");
            }
            if (win.strip().Accessible.name === "") return win.fail("the strip has no accessible name");
            if (win.checked().join() !== "side-chats") return win.fail("checked: " + win.checked().join());
            win.mark = win.benchX();
            if (Math.abs(win.mark - (win.strip().width + win.sideFull)) > 2) return win.fail("the grid starts at " + win.mark);
            win.click(win.btn("archive"));
            win.next("st-archive");
            return;
        }
        case "st-archive":
            if (!App.archiveShown) return win.later("the archive view");
            if (win.checked().join() !== "side-archive" || App.layout.sideView !== "archive") return win.later("Archive checked (" + win.checked().join() + ")");
            win.click(win.btn("search"));
            win.next("st-search");
            return;
        case "st-search":
            if (App.archiveShown || !win.lp().searchField.activeFocus) return win.later("the search field has the keyboard");
            if (win.checked().join() !== "side-search" || App.layout.sideView !== "search") return win.later("Search checked");
            win.click(win.btn("search"));
            win.next("st-hidden");
            return;
        case "st-hidden": {
            if (App.layout.sideShown) return win.later("the side area hides");
            if (win.checked().length !== 0) return win.fail("a view stays checked while hidden: " + win.checked().join());
            if (!win.strip().visible) return win.fail("the strip goes with the side area");
            if (Math.abs(win.benchX() - win.strip().width) > 2) return win.later("the grid takes the room (x " + win.benchX() + ")");
            if (win.benchW() < win.mark2 + win.sideFull - 2 && win.mark2 > 0) return win.fail("the grid is not wider");
            if (win.form !== "full") return win.fail("the form after hiding: " + win.form);
            win.keyWith(Qt.Key_B, Qt.ControlModifier);
            win.next("st-shown");
            return;
        }
        case "st-shown":
            if (!App.layout.sideShown) return win.later("Ctrl+B shows the side area");
            if (win.checked().join() !== "side-search") return win.later("the view is checked again");
            if (Math.abs(win.benchX() - win.mark) > 2) return win.later("the grid is back at " + win.mark + " (" + win.benchX() + ")");
            win.next("st-stop");
            return;
        case "st-stop": {
            const list = win.strip().buttonList();
            const stops = list.filter(b => b.focusPolicy === Qt.TabFocus);
            if (stops.length !== 1 || stops[0].objectName !== "side-search") return win.fail("the strip's Tab stops: " + stops.length);
            stops[0].forceActiveFocus(Qt.TabFocusReason);
            win.key(Qt.Key_Down);
            win.next("st-down");
            return;
        }
        case "st-down":
            if (win.activeFocusItem === null || win.activeFocusItem.objectName !== "side-accounts") return win.later("Down moves to Accounts (" + win.activeFocusItem + ")");
            win.key(Qt.Key_Up);
            win.next("st-up");
            return;
        case "st-up":
            if (win.activeFocusItem === null || win.activeFocusItem.objectName !== "side-search") return win.later("Up moves back to Search");
            win.key(Qt.Key_Up);
            win.next("st-up2");
            return;
        case "st-up2":
            if (win.activeFocusItem === null || win.activeFocusItem.objectName !== "side-archive") return win.later("Up moves to Archive");
            win.key(Qt.Key_Space);
            win.next("st-space");
            return;
        case "st-space":
            if (!App.archiveShown) return win.later("Space presses Archive");
            win.done();
            return;

        // ---- accounts ----
        case "ac-start": {
            if (App.accountActions.length < 3 || App.conversations.count === 0) return win.later("three accounts");
            win.click(win.btn("accounts"));
            win.next("ac-view");
            return;
        }
        case "ac-view": {
            const v = win.named("accountsView");
            if (v === null || !v.visible || App.layout.sideView !== "accounts") return win.later("the Accounts view");
            win.saved = v;
            for (let i = 0; i < 3; ++i) {
                const e = v.panel.accountEntry(i);
                if (e === null || e.label === "") return win.later("an entry with a name (" + i + ")");
            }
            if (win.checked().join() !== "side-accounts") return win.fail("Accounts is not checked");
            const e = v.panel.accountEntry(1);
            win.clickWith(e, e.width * 0.3, e.height / 2, Qt.NoModifier);
            win.next("ac-pick");
            return;
        }
        case "ac-pick": {
            if (App.layout.sideView !== "chats") return win.later("a click on an account goes back to Chats");
            if (App.shownCount !== 1 || App.currentAccount !== App.accountActions[1].account) return win.fail("only the picked account is shown (" + App.shownCount + ")");
            if (win.checked().join() !== "side-chats") return win.fail("Chats is not checked");
            win.click(win.btn("accounts"));
            win.next("ac-again");
            return;
        }
        case "ac-again": {
            const v = win.named("accountsView");
            if (!v.visible || App.layout.sideView !== "accounts") return win.later("the Accounts view again");
            const e = v.panel.accountEntry(0);
            win.clickWith(e, e.width * 0.3, e.height / 2, Qt.ControlModifier);
            win.next("ac-ctrl");
            return;
        }
        case "ac-ctrl": {
            if (App.shownCount !== 2) return win.later("Ctrl+click adds an account (" + App.shownCount + ")");
            if (App.layout.sideView !== "accounts" || !win.named("accountsView").visible) return win.fail("Ctrl+click leaves the Accounts view");
            win.saved.panel.lastAccountStays.connect(() => { win.stays += 1; });
            const e = win.saved.panel.accountEntry(1);
            win.clickWith(e, e.width * 0.3, e.height / 2, Qt.ControlModifier);
            win.next("ac-last");
            return;
        }
        case "ac-last": {
            if (App.shownCount !== 1) return win.later("Ctrl+click takes one out (" + App.shownCount + ")");
            const e = win.saved.panel.accountEntry(0);
            win.clickWith(e, e.width * 0.3, e.height / 2, Qt.ControlModifier);
            win.next("ac-stays");
            return;
        }
        case "ac-stays":
            if (win.stays < 1) return win.later("the last account says it stays");
            if (App.shownCount !== 1) return win.fail("the last shown account was taken out");
            if (win.saved.panel.lastStaysText === "") return win.fail("no tooltip text");
            if (App.layout.sideView !== "accounts") return win.fail("left the Accounts view");
            win.done();
            return;

        // ---- width ----
        case "wd-open": {
            if (!win.ready(1)) return win.later("the chat");
            if (win.sideFull !== Math.round(win.gu(21))) return win.fail("the default width " + win.sideFull);
            win.mark = win.benchX();
            win.mark2 = win.benchW();
            const d = win.named("sideDivider");
            if (d === null || !d.visible) return win.fail("no divider");
            if (d.Accessible.name === "") return win.fail("the divider has no accessible name");
            const p = d.mapToItem(win.contentItem, d.width / 2, d.height / 2);
            win.saved = { x: p.x, y: p.y };
            win.ev.mouseMove(win.contentItem, p.x, p.y, -1, Qt.NoButton, Qt.NoModifier);
            win.ev.mousePress(win.contentItem, p.x, p.y, Qt.LeftButton, Qt.NoModifier, -1);
            for (let i = 1; i <= 8; ++i) {
                win.ev.mouseMove(win.contentItem, p.x + i * 12, p.y, -1, Qt.LeftButton, Qt.NoModifier);
            }
            win.next("wd-dragging");
            return;
        }
        case "wd-dragging":
            if (win.sideFull <= Math.round(win.gu(21)) + 20) return win.later("the width follows the drag (" + win.sideFull + ")");
            win.ev.mouseRelease(win.contentItem, win.saved.x + 96, win.saved.y, Qt.LeftButton, Qt.NoModifier, -1);
            win.next("wd-dragged");
            return;
        case "wd-dragged": {
            if (App.layout.sideWidth <= Math.round(win.gu(21)) + 20) return win.later("the width is saved (" + App.layout.sideWidth + ")");
            if (App.layout.sideWidth !== Math.round(App.layout.sideWidth)) return win.fail("not whole pixels");
            if (win.benchX() <= win.mark + 20) return win.later("the grid moved right (" + win.benchX() + ")");
            if (win.benchW() >= win.mark2 - 20) return win.fail("the grid is not narrower");
            win.mark = App.layout.sideWidth;
            const d = win.named("sideDivider");
            d.forceActiveFocus(Qt.TabFocusReason);
            win.key(Qt.Key_Left);
            win.next("wd-key");
            return;
        }
        case "wd-key":
            if (Math.abs(App.layout.sideWidth - (win.mark - win.gu(1))) > 1) return win.later("Left narrows by a grid unit (" + App.layout.sideWidth + ")");
            win.key(Qt.Key_Right);
            win.key(Qt.Key_Right);
            win.next("wd-key2");
            return;
        case "wd-key2": {
            if (Math.abs(App.layout.sideWidth - (win.mark + win.gu(1))) > 1) return win.later("Right widens by a grid unit (" + App.layout.sideWidth + ")");
            win.mark = App.layout.sideWidth;
            {
                // (The divider moved with the width: the double click goes where it stands now.)
                const d = win.named("sideDivider");
                const p = d.mapToItem(win.contentItem, d.width / 2, d.height / 2);
                win.ev.mouseDoubleClickSequence(win.contentItem, p.x, p.y, Qt.LeftButton, Qt.NoModifier, -1);
            }
            win.next("wd-double");
            return;
        }
        case "wd-double": {
            if (App.layout.sideWidth !== 0) return win.later("a double click puts back the default (" + App.layout.sideWidth + ")");
            if (win.sideFull !== Math.round(win.gu(21))) return win.fail("the default is not back");
            // Set it for the restart and show the Accounts view.
            App.layout.setSideWidth(Math.round(win.gu(27)));
            App.layout.setSideView("accounts");
            win.next("wd-save");
            return;
        }
        case "wd-save":
            if (win.sideFull !== Math.round(win.gu(27))) return win.later("27 grid units");
            console.warn("SAVED=" + App.layout.savedText());
            win.done();
            return;
        case "wa-check": {
            if (win.named("accountsView") === null) return win.later("the window");
            if (App.layout.sideView !== "accounts" || !App.layout.sideShown) return win.later("the view and shown come back (" + App.layout.sideView + ", " + App.layout.sideShown + ", " + App.layout.sideWidth + ", " + App.layout.savedText().slice(0, 120) + ")");
            if (App.layout.sideWidth !== Math.round(win.gu(27)) || win.sideFull !== Math.round(win.gu(27))) return win.fail("the width came back as " + App.layout.sideWidth);
            if (!win.named("accountsView").visible) return win.later("the Accounts view is shown");
            win.done();
            return;
        }

        // ---- right ----
        case "rt-open": {
            if (!win.ready(1)) return win.later("the chat");
            App.layout.openChat(App.conversationAt(1), false, "beside");
            win.next("rt-two");
            return;
        }
        case "rt-two": {
            if (!win.ready(2)) return win.later("two groups");
            if (win.form !== "full") return win.fail("the form is " + win.form);
            if (!win.atLeftEdge()) {
                // (In a right-to-left application the default edge is drawn at the visual right.)
                if (!(win.kase === "right-rtl" && win.strip().visualRight)) return win.later("the default edge");
            }
            win.mark = win.sideFull;
            win.rightClick(win.btn("chats"));
            win.next("rt-menu");
            return;
        }
        case "rt-menu": {
            const e = win.menuEntry();
            if (!win.strip().menu.opened || e === null) return win.later("the menu opens");
            const want = win.kase === "right-rtl" ? "Move to Left Edge" : "Move to Right Edge";
            if (e.text !== want) return win.fail("the entry says '" + e.text + "', wanted '" + want + "'");
            win.click(e);
            win.next("rt-moved");
            return;
        }
        case "rt-moved": {
            if (App.layout.sideAt !== "right") return win.later("the layout says right");
            const st = win.strip();
            if (win.kase === "right-rtl") {
                if (Math.abs(win.lx(st)) > 2 || win.listIndex() !== win.pageStack.depth - 1) return win.later("the strip at the visual left (" + win.lx(st) + ")");
                if (win.lx(win.lp()) < win.lx(st) + st.width - 2) return win.later("the side area is beside the strip (list " + win.lx(win.lp()) + " w " + win.lp().width + ", strip " + win.lx(st) + " w " + st.width + ", bench " + win.benchX() + " w " + win.benchW() + ", stack x " + win.pageStack.x + " w " + win.pageStack.width + " lm " + win.pageStack.anchors.leftMargin + " rm " + win.pageStack.anchors.rightMargin + " mir " + win.pageStack.LayoutMirroring.enabled + " cv x " + win.pageStack.columnView.x + " w " + win.pageStack.columnView.width + " cx " + win.pageStack.columnView.contentX + ")");
                if (win.benchX() < win.lx(win.lp()) + win.lp().width - 2) return win.later("the groups at the right of the side area");
                win.rightClick(win.btn("chats"));
                win.next("rt-menu2");
                return;
            }
            if (!win.atRightEdge()) return win.later("the strip at the right edge (" + win.lx(st) + ")");
            const d = win.named("sideDivider");
            if (!d.visible || win.lx(d) + d.width > win.lx(st) + 2 || win.lx(d) < win.lx(win.lp()) - 2) return win.fail("the divider is not at the side area's left edge (" + win.lx(d) + ")");
            if (win.benchX() > 2 || win.gridRight() > win.lx(win.lp()) + 2) return win.later("the groups are not at the left (bench " + win.benchX() + ", grid right " + win.gridRight() + ", list " + win.lx(win.lp()) + " w " + win.lp().width + ", strip " + win.lx(st) + ", depth " + win.pageStack.depth + ", idx " + win.listIndex() + ")");
            win.mark2 = win.benchW();
            win.menuEntryText = "";
            const p = d.mapToItem(win.contentItem, d.width / 2, d.height / 2);
            win.saved = { x: p.x, y: p.y };
            win.ev.mouseMove(win.contentItem, p.x, p.y, -1, Qt.NoButton, Qt.NoModifier);
            win.ev.mousePress(win.contentItem, p.x, p.y, Qt.LeftButton, Qt.NoModifier, -1);
            for (let i = 1; i <= 8; ++i) {
                win.ev.mouseMove(win.contentItem, p.x - i * 12, p.y, -1, Qt.LeftButton, Qt.NoModifier);
            }
            win.next("rt-dragging");
            return;
        }
        case "rt-menu2": {
            const e = win.menuEntry();
            if (!win.strip().menu.opened || e === null) return win.later("the menu opens again");
            if (e.text !== "Move to Right Edge") return win.later("the entry names the visual edge (" + e.text + ")");
            win.done();
            return;
        }
        case "rt-dragging":
            if (win.sideFull <= win.mark + 20) return win.later("a drag to the left widens the side area (" + win.sideFull + ")");
            win.ev.mouseRelease(win.contentItem, win.saved.x - 96, win.saved.y, Qt.LeftButton, Qt.NoModifier, -1);
            win.next("rt-dragged");
            return;
        case "rt-dragged":
            if (App.layout.sideWidth <= win.mark + 20) return win.later("the width is saved (" + App.layout.sideWidth + ")");
            if (win.benchW() >= win.mark2 - 20) {
                let d = "";
                for (let i = 0; i < win.pageStack.depth; ++i) { const pg = win.pageStack.get(i); d += " [" + i + " " + (pg === win.lp() ? "list" : "other") + " x" + win.lx(pg) + " w" + pg.width + " fill" + pg.Kirigami.ColumnView.fillWidth + " pref" + pg.Kirigami.ColumnView.preferredWidth + "]"; }
                return win.later("the grid is narrower (side " + win.sideFull + ", col " + win.listColumn + ")" + d + " cv " + win.pageStack.columnView.width + " mode " + win.pageStack.columnView.columnResizeMode);
            }
            if (!win.atRightEdge()) return win.fail("the edge moved while dragging");
            win.keyWith(Qt.Key_B, Qt.ControlModifier);
            win.next("rt-hidden");
            return;
        case "rt-hidden":
            if (App.layout.sideShown) return win.later("Ctrl+B hides");
            if (win.gridRight() < win.contentItem.width - win.strip().width - 4) return win.later("the grid takes the room (" + win.gridRight() + ")");
            win.keyWith(Qt.Key_B, Qt.ControlModifier);
            win.next("rt-shown");
            return;
        case "rt-shown": {
            if (!App.layout.sideShown) return win.later("Ctrl+B shows");
            if (!win.atRightEdge() || win.gridRight() > win.lx(win.lp()) + 2) return win.later("the area is back at the right");
            const stops = win.stopsOf(win.workbench.groups);
            if (stops.length < 3 || stops[stops.length - 1] !== win.lp() || stops[0] === win.lp()) return win.fail("F6 stops: the side area is not last (" + stops.length + ")");
            win.workbench.groups.itemAt(1).page.timeline.rowList.forceActiveFocus(Qt.TabFocusReason);
            win.key(Qt.Key_F6);
            win.next("rt-f6");
            return;
        }
        case "rt-f6":
            if (!win.within(win.activeFocusItem, win.lp())) return win.later("F6 from the last group reaches the side area");
            win.keyWith(Qt.Key_F6, Qt.ShiftModifier);
            win.next("rt-f6b");
            return;
        case "rt-f6b":
            if (win.within(win.activeFocusItem, win.lp())) return win.later("Shift+F6 leaves the side area");
            if (!win.within(win.activeFocusItem, win.workbench.groups.itemAt(1).page)) return win.later("Shift+F6 goes back to the last group");
            console.warn("SAVED=" + App.layout.savedText());
            win.done();
            return;
        case "ra-check":
            if (win.workbench === null || !win.started) return win.later("the window");
            if (App.layout.sideAt !== "right") return win.later("the edge comes back (" + App.layout.sideAt + ")");
            if (!win.atRightEdge()) return win.later("the strip is at the right edge after a restart");
            win.done();
            return;

        // ---- settings-edge ----
        case "se-open": {
            if (!win.ready(1)) return win.later("the chat");
            win.click(win.btn("settings"));
            win.next("se-page");
            return;
        }
        case "se-page": {
            const c = win.settingsPage ? win.find(win.settingsPage, i => i.objectName === "side-edge") : null;
            if (c === null || !c.visible || !win.settingsOpen) return win.later("the Settings page");
            if (c.currentIndex !== 0) return win.fail("the choice starts at Left");
            win.saved = c;
            c.activated(1);
            win.next("se-moved");
            return;
        }
        case "se-moved":
            if (App.layout.sideAt !== "right") return win.later("the choice moves the area");
            if (!win.atRightEdge()) return win.later("the strip at the right edge, Settings open (strip " + win.lx(win.strip()) + ", list idx " + win.listIndex() + " of " + win.pageStack.depth + " x " + win.lx(win.lp()) + " w " + win.lp().width + ", wanted " + win.listWanted + ", nudge " + win.layoutNudge + ")");
            if (win.saved.currentIndex !== 1) return win.fail("the choice shows Right");
            win.rightClick(win.btn("chats"));
            win.next("se-menu");
            return;
        case "se-menu": {
            const e = win.menuEntry();
            if (!win.strip().menu.opened || e === null) return win.later("the menu opens");
            if (e.text !== "Move to Left Edge") return win.fail("the entry says " + e.text);
            win.click(e);
            win.next("se-back");
            return;
        }
        case "se-back":
            if (App.layout.sideAt !== "left") return win.later("the menu moves it back");
            if (win.saved.currentIndex !== 0) return win.later("the choice reflects the menu move");
            if (!win.atLeftEdge()) return win.later("the strip at the left edge again");
            win.done();
            return;

        // ---- rail-overlay ----
        case "ro-open": {
            if (!win.ready(1)) return win.later("the chat");
            if (win.kase === "right-overlay") App.layout.setSideEdge("right");
            App.layout.openChat(App.conversationAt(1), false, "beside");
            win.next("ro-two");
            return;
        }
        case "ro-two":
            if (!win.ready(2)) return win.later("two groups");
            win.width = Math.round(win.sideWidth + win.gu(52));
            win.next("ro-rail");
            return;
        case "ro-rail": {
            if (win.form !== "rail") return win.later("the rail form (" + win.form + ")");
            if (win.lp().rail !== true) return win.later("the list is a rail");
            // (The layout has settled: the grid ends where the strip, or the rail, begins.)
            const room = win.contentItem.width - win.strip().width - win.lp().railWidth;
            if (win.kase === "right-overlay" && (Math.abs(win.gridRight() - room) > 3 || win.layoutNudge !== 0)) return win.later("the grid has its room (" + win.gridRight() + " of " + room + ")");
            win.mark = win.gridX();
            win.mark2 = win.gridRight();
            const g0 = win.workbench.groups.itemAt(0);
            win.saved = { gx: g0.mapToItem(win.contentItem, 0, 0).x, gw: g0.width };
            win.click(win.btn("search"));
            win.next("ro-search");
            return;
        }
        case "ro-search": {
            const col = win.lp();
            if (!win.overlayWanted || Math.abs(col.width - win.sideFull) > 2) return win.later("the overlay at its full width (" + col.width + ")");
            if (win.lp().railLook) return win.fail("the overlay looks like the rail");
            if (!col.searchField.activeFocus) return win.later("the search field has the keyboard");
            if (Math.abs(win.gridX() - win.mark) > 2 || Math.abs(win.gridRight() - win.mark2) > 2) return win.later("the grid moved (" + win.gridX() + ", " + win.gridRight() + " from " + win.mark + ", " + win.mark2 + ") bench x " + win.benchX() + " w " + win.benchW() + " lp " + win.workbench.leftPadding + " rp " + win.workbench.rightPadding + " shift " + win.workbench.shiftBy + " ov " + win.overlayShift + " stack x " + win.pageStack.x + " w " + win.pageStack.width + " list w " + win.lp().width + " x " + win.lx(win.lp()));
            const g0 = win.workbench.groups.itemAt(0);
            if (Math.abs(g0.mapToItem(win.contentItem, 0, 0).x - win.saved.gx) > 2 || Math.abs(g0.width - win.saved.gw) > 2) return win.fail("a group moved");
            if (win.kase === "right-overlay") {
                const st = win.strip();
                if (!win.atRightEdge()) return win.fail("the overlay's strip is not at the right edge");
                if (Math.abs(win.lx(col) + col.width - win.lx(st)) > 3) return win.fail("the overlay does not open from the strip (" + win.lx(col) + " + " + col.width + ")");
                if (win.lx(col) >= win.lx(st) - 100) return win.fail("the overlay has no room");
            }
            win.key(Qt.Key_Escape);
            win.next("ro-closed");
            return;
        }
        case "ro-closed":
            if (win.overlayWanted) return win.later("Escape closes the overlay");
            if (App.layout.sideView !== "chats" || win.checked().join() !== "side-chats") return win.later("Chats are checked again");
            if (win.lp().railLook !== true || Math.abs(win.lp().width - win.lp().railWidth) > 2) return win.later("the rail is back");
            if (Math.abs(win.gridX() - win.mark) > 2) return win.fail("the grid moved back wrongly");
            win.click(win.btn("accounts"));
            win.next("ro-accounts");
            return;
        case "ro-accounts": {
            const v = win.named("accountsView");
            if (!win.overlayWanted || !v.visible || Math.abs(v.width - win.sideFull) > 2) return win.later("the Accounts overlay at its full width");
            if (Math.abs(win.gridX() - win.mark) > 2) return win.fail("the grid moved under the Accounts overlay");
            const out = win.named("overlayOutside");
            win.click(out);
            win.next("ro-out");
            return;
        }
        case "ro-out":
            if (win.overlayWanted) return win.later("a click outside closes the overlay");
            if (App.layout.sideView !== "chats") return win.later("Chats come back");
            win.done();
            return;

        // ---- narrow ----
        case "nw-check": {
            if (win.form !== "narrow") return win.later("the narrow form (" + win.form + ")");
            const s = win.strip();
            if (s !== null && s.visible) return win.fail("the narrow form has a strip");
            if (win.named("accountsView") !== null && win.named("accountsView").visible) return win.fail("an Accounts view in the narrow form");
            win.globalDrawer.open();
            win.next("nw-open");
            return;
        }
        case "nw-open":
            if (!win.globalDrawer.drawerOpen) return win.later("the drawer opens");
            if (win.globalDrawer.accountEntry(0) === null || win.globalDrawer.allChats() === null) return win.fail("the drawer has no accounts");
            if (!win.globalDrawer.accountEntry(0).visible) return win.fail("the first account is not shown");
            win.done();
            return;
        }
    }
}
"##;

/// The saved layout of the first start of `width`, read from its output.
fn saved_of(out: &str) -> Option<String> {
    let line = out.lines().find(|l| l.contains("SAVED="))?;
    Some(line.split("SAVED=").nth(1)?.trim().to_owned())
}

fn run(case: &str) -> i32 {
    let narrow = case == "narrow";
    let app = App::start(StartOptions {
        launch: Launch::Fixture(FixtureOptions {
            messages_per_conversation: 20,
            accounts: if case == "accounts" { 3 } else { 1 },
            ..FixtureOptions::default()
        }),
        ..StartOptions::default()
    })
    .expect("start the app");
    let handle = app.handle();
    let script = SCRIPT
        .replace("SIDE_CASE", case)
        .replace("WIN_WIDTH", if narrow { "500" } else { "1500" });

    cxx_qt::init_crate!(kourier_qt);
    kourier_qt::set_context(UiContext {
        app: handle.clone(),
    });
    kourier_qt::set_options(UiOptions {
        restore_seed: std::env::var("KOURIER_SIDE_WIN_SEED")
            .ok()
            .or_else(|| Some(kourier_viewmodel::layout::Layout::default().to_saved())),
        ..UiOptions::default()
    });
    let mut qt = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        kourier_qt::install_image_provider(engine.as_mut());
        engine.load_data(
            &QByteArray::from(script.as_str()),
            &QUrl::from("qrc:/qt/qml/app/kourier/qml/side_win_ui_test.qml"),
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

fn child(exe: &std::path::Path, case: &str, seed: Option<&str>) -> (bool, String) {
    let mut cmd = Command::new(exe);
    cmd.env("KOURIER_SIDE_WIN_CASE", case);
    if let Some(seed) = seed {
        cmd.env("KOURIER_SIDE_WIN_SEED", seed);
    }
    if case == "right-rtl" {
        // The matrix's `rtl` look: Qt takes the direction from the locale.
        cmd.env("LANG", "he_IL.UTF-8").env("LANGUAGE", "he");
        cmd.env_remove("LC_ALL");
    }
    let out = cmd.output().expect("run a case");
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    print!("{}", String::from_utf8_lossy(&out.stdout));
    eprint!("{said}");
    let errors = support::script_errors(&said);
    for line in &errors {
        println!("    script error: {line}");
    }
    (out.status.success() && errors.is_empty(), said)
}

fn main() {
    support::answer_list("side_win_ui");
    // SAFETY: single-threaded test binary, before the app and Qt start.
    unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    // SAFETY: as above.
    unsafe { std::env::set_var("QT_FORCE_STDERR_LOGGING", "1") };
    if let Ok(case) = std::env::var("KOURIER_SIDE_WIN_CASE") {
        std::process::exit(run(&case));
    }
    let exe = std::env::current_exe().expect("the test binary");
    let only = std::env::var("KOURIER_SIDE_WIN_ONLY").unwrap_or_default();
    let mut failed = 0;
    for case in [
        "strip",
        "accounts",
        "width",
        "rail-overlay",
        "narrow",
        "right",
        "right-rtl",
        "right-overlay",
        "settings-edge",
    ] {
        if !only.is_empty() && !only.split(',').any(|c| c == case) {
            continue;
        }
        let (mut ok, said) = child(&exe, case, None);
        if ok && case == "right" {
            match saved_of(&said) {
                Some(seed) => ok = child(&exe, "right-again", Some(&seed)).0,
                None => {
                    println!("    the first start saved no layout");
                    ok = false;
                }
            }
        }
        if ok && case == "width" {
            // The second start of the same profile: the first one's saved layout is the seed.
            match saved_of(&said) {
                Some(seed) => ok = child(&exe, "width-again", Some(&seed)).0,
                None => {
                    println!("    the first start saved no layout");
                    ok = false;
                }
            }
        }
        if ok {
            println!("the side area in the main window: {case} ... ok");
        } else {
            println!("the side area in the main window: {case} ... FAILED");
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
