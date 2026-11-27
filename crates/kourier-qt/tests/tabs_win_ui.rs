//! The tabs of the workbench in the real main window (L4a2): list | workbench over the real core on the
//! fake network, offscreen, `harness = false`, real mouse and key events (`TestEvent`), one child process
//! per case:
//!
//! - `same-page`: two chats as tabs of ONE group (the first opened as a preview, pinned by a double click);
//!   a click on the other tab switches the rows and keeps the SAME `ChatPage` object, each chat keeps its
//!   own draft in the composer, the switch is one activation (the tab is the active one, one group), and
//!   the group view clips its children;
//! - `preview`: a click on a list row opens a PREVIEW tab (the title label is italic), a click on another
//!   row replaces it (still one tab), a double click on the tab pins it, a click on a third row adds a new
//!   preview tab beside it; typing a letter in a preview tab's composer pins it (the title turns upright)
//!   and a click on another row then adds a new preview tab beside it; a tab shown again with a saved
//!   draft keeps its preview flag (a restored draft is not an edit); a file added to its composer pins it;
//! - `close`: a real click on `tabClose` (accessible name "Close <title>") and a middle click each close a
//!   tab; closing the active tab shows the most recently used one; closing a group's last tab drops the
//!   group (the other takes the whole width and the focus); the last tab of the last group leaves the
//!   placeholder and the keyboard on the list;
//! - `focus-tab`: a click on a tab of the NOT focused group focuses that group (accent line, `App.timeline`)
//!   and the keyboard lands in that group's composer; the shown tab of the focused group has the style's
//!   "selected" look (Breeze's top line), the shown tab of the other group is plain (`plain`, no line);
//! - `row-keys` (L4c): the tab row is ONE Tab stop: the walk from the stop before the row to the
//!   composer meets it once, with three tabs (one a preview) and again with five (the same presses); Left and Right move the keyboard along the
//!   row WITHOUT showing a tab (`App.timeline` stays), Home and End go to the ends, no wrap-around; Space shows the
//!   focused tab and the composer has the keyboard; Return (a stand-in event) shows it too; in a mirrored window
//!   Left goes to the next tab; a stand-in auto-repeat of an arrow is taken, one of Tab is not;
//! - `unread`: arrivals (`FixtureOptions::arrivals_unread`) in a chat whose tab is not the shown one show
//!   the unread count on the tab; activating it in the focused group clears it; in the shown tab of the NOT
//!   focused group it stays until that group is focused ("Focus decides");
//! - `tab-keys` (L6a): one group, three tabs opened A, B, C: Ctrl+Tab and the release of Ctrl shows B, again shows C
//!   (the two last flip); Ctrl held with Tab twice goes two back in the recently-used order; the switcher's rows
//!   while Ctrl is held are in that order (titles compared), Escape cancels (the shown tab stays); Ctrl+PgDn and
//!   Ctrl+PgUp go by place, round; Alt+1 and Alt+9 (the last); after each the shown chat's composer has the keyboard;
//! - `group-keys` (L6a): two groups: Ctrl+1 and Ctrl+2 focus them (`App.timeline` follows), Ctrl+3 with one tab does
//!   nothing, with two tabs makes a third group; Ctrl+Alt+Left and Right move the active tab to the previous or next
//!   group and, from the last, make a new one (nothing from the first); Ctrl+Shift+PgUp and PgDn move it in its row;
//!   Ctrl+\ starts the chooser of Open to the Side as F3 does;
//! - `close-keys` (L6a): Ctrl+W closes the active tab (the keyboard is in the tab that becomes active), Ctrl+Shift+T
//!   brings it back in its place; Ctrl+W with no tab open closes the window;
//! - `settings` (L7a): one group with two chats; Settings opens as a pinned tab after the active one, shown, the
//!   keyboard on the page, no chat read or acted on (`chatShown`, `chatKeys` false); the strip's button and Ctrl+,
//!   while a chat tab is shown reveal the same tab (no second); in a two-group layout it opens from the unfocused
//!   group's side where it stands and focuses that group; About inside the tab with a Back action, Alt+Left and Escape
//!   going back, leaving the tab and coming back shows Settings; closing it (the cross, Ctrl+W) gives the keyboard to
//!   the tab that becomes active; the narrow form shows it in the all-tabs row and Back goes to the list;
//! - `details` (L7b): a person's or a group's page as a tab. A 1:1 chat opened as a preview: a click on its header pins
//!   the chat's tab and a details tab follows it (a preview, shown, the person's name and picture, the page filling the
//!   group, the keyboard on it); Alt+Left shows the chat and the preview closes; open again, pin the details tab by a
//!   double click, Back shows the chat and the pinned tab stays and shows again with a click; with the details tab in
//!   group 1 and its group chat moved to group 2 a sender's request STACKS on it (`levels`, the tab's kind unchanged),
//!   and a header click on another chat of group 2 closes the tab in group 1 and opens it in group 2; the window holds
//!   one details tab at every step; the narrow form lists it in the all-tabs row and Back goes to the origin chat's tab;
//! - `viewer` (L8a): a picture, an album or a 3D model as the ONE viewer tab. In the media chat (a preview) a real click
//!   on a bubble's picture pins the chat's tab and opens a viewer tab after it (a preview, shown, "Picture", an icon,
//!   the viewer filling the group's page area, the keyboard in it, the chat behind it not read or acted on); Escape shows
//!   the chat and the viewer tab is gone, the keyboard back in the chat; again, then F11: the viewer covers the whole
//!   window (its geometry is the window's) and a real click where a conversation row lies under it opens nothing,
//!   Escape puts it back into the tab (the group's geometry), a second Escape goes to the chat; a viewer pinned by a
//!   double click on its tab stays after Escape, shows again with a click on its tab and the cross closes it; in a
//!   two-group layout an open from group 2 closes the viewer tab of group 1 (an album: "Album"); a 3D model's bubble
//!   opens the same one tab (the software backend: the still, titled with the file's name);
//! - `search` (L8b): the message search as the ONE Search tab. A word typed key by key into the side field, a real click on
//!   "Open in Tab": one Search tab in the focused group (pinned, shown, "Search: garden", the keyboard in its field, the hits
//!   in its page area), the side field empty on Chats; a word typed in the side field now filters chats only (the quiet line,
//!   no hits under the chats, the tab's hits unchanged) and a real click on "Search in Tab" moves its text into the tab; a real
//!   click on a hit opens its chat in the focused group (the Search tab stays, its current hit too), the keyboard in the
//!   timeline; Ctrl+Tab comes back to the same hit (the keyboard on it); Ctrl+W closes the tab and the side field searches messages again;
//!   `.*` is carried over by "Open in Tab"; with the tab in another group "Search in Tab" shows it there (one tab); the narrow
//!   form: Back from the Search tab goes to the list, "Search in Tab" there shows the tab, and Back from a chat a hit opened
//!   shows the Search tab again with the keyboard on that hit;
//! - `restore-tabs`: a seeded layout with several tabs per group: the tab order, the shown tab, the preview
//!   flag and the focus come back;
//! - `details-kde`, `group-keys-kde`, `viewer-kde`, `search-kde` (L7b, L8a, L8b): those cases in the app's style (`QApplication`, `org.kde.desktop`, the
//!   KDE platform theme, private XDG directories). There the TabBar's own child made the Container build the style's
//!   list first, and every tab made later (a details tab, a tab moved in, the narrow row) stayed out of the bar.
//!
//! In every case, at every tick, each tab of a group's Repeater must be in that group's bar and placed by its shown
//! list (`barProblem()`; five ticks of grace).
//!
//! `KOURIER_TABS_WIN_ONLY=a,b` picks cases. The parent fails on a script error.

mod support;

use std::process::Command;
use std::time::Duration;

use cxx_qt_lib::{QByteArray, QGuiApplication, QQmlApplicationEngine, QUrl};
use cxx_qt_lib_extras::QApplication;
use kourier_app::{App, Arrivals, FixtureOptions, Launch, StartOptions};
use kourier_model::ConversationId;
use kourier_qt::{UiContext, UiOptions};
use kourier_viewmodel::layout::{At, How, Layout, TabKind};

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

    readonly property string kase: "TABS_CASE"
    readonly property real timerConv: TIMER_CONV
    property string step: "start"
    property int waits: 0
    property var ev: null
    property real first: 0
    property real second: 0
    property real third: 0
    property var pageObj: null
    property int lastUnread: 0
    property int cycle1: 0
    property real shownBefore: 0
    property real wantConv: 0
    property bool busy: false
    property string who: ""
    property int barBad: 0
    property real photo: 0
    property int viewersBefore: 0
    property int scan: 0
    property var vgeo: null
    property var bubble: null

    Component {
        id: bubbleComponent
        ImageBlock {}
    }

    property bool closeSeen: false
    onClosedForGood: win.closeSeen = true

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
    function keyWith(k: int, modifiers: int): void {
        if (!win.ev.keyClick(k, modifiers, -1)) win.fail("the key event was not delivered");
    }
    function press(k: int, modifiers: int): void {
        if (!win.ev.keyPress(k, modifiers, -1)) win.fail("the key press was not delivered");
    }
    function release(k: int, modifiers: int): void {
        if (!win.ev.keyRelease(k, modifiers, -1)) win.fail("the key release was not delivered");
    }
    // Ctrl+Tab pressed and the Tab let go, Ctrl still held (the switcher stands). (QTest sends a release of the
    // modifier keys with a release that names them, so the release names none; Shift goes by itself.)
    function ctrlTab(back: bool): void {
        win.press(Qt.Key_Control, Qt.ControlModifier);
        win.press(back ? Qt.Key_Backtab : Qt.Key_Tab, back ? Qt.ControlModifier | Qt.ShiftModifier : Qt.ControlModifier);
        win.release(back ? Qt.Key_Backtab : Qt.Key_Tab, Qt.NoModifier);
        if (back) win.release(Qt.Key_Shift, Qt.NoModifier);
    }
    // A quick Ctrl+Tab: Ctrl pressed, Tab pressed and let go, Ctrl let go.
    function quickTab(): void {
        win.ctrlTab(false);
        win.release(Qt.Key_Control, Qt.NoModifier);
    }
    // The titles of the tabs of `view` for the chats `ids` (what the switcher's rows must show).
    function titlesOf(view: Item, ids: var): var {
        return ids.map(id => win.titleOf(win.tabFor(view, id)).text);
    }
    function switcherTitles(): var {
        return win.tabSwitch.order.map(r => r.title);
    }
    function click(item: Item, x: real, y: real): void {
        if (!win.ev.mouseClick(item, x, y, Qt.LeftButton, Qt.NoModifier, -1)) win.fail("the mouse event was not delivered");
    }
    function clickMiddle(item: Item): void {
        if (!win.ev.mouseClick(item, item.width * 0.4, item.height / 2, Qt.MiddleButton, Qt.NoModifier, -1)) win.fail("the middle click was not delivered");
    }
    function doubleClick(item: Item): void {
        const p = item.mapToItem(win.contentItem, item.width * 0.4, item.height / 2);
        if (!win.ev.mouseDoubleClickSequence(win.contentItem, p.x, p.y, Qt.LeftButton, Qt.NoModifier, -1)) win.fail("the double click was not delivered");
    }
    function find(root: Item, pred: var): Item {
        if (pred(root)) return root;
        for (const child of root.children) {
            const hit = win.find(child, pred);
            if (hit) return hit;
        }
        return null;
    }
    // The kinds of a group's tabs, and its shown tab's kind ("" when none).
    function kinds(view: Item): var {
        return win.tabs(view).map(t => t.model.kind);
    }
    function activeKind(view: Item): string {
        for (const t of win.tabs(view)) {
            if (t.model.active) return t.model.kind;
        }
        return "";
    }
    // How many person or group tabs the whole layout holds.
    function detailsCount(): int {
        let n = 0;
        for (const v of win.views()) {
            for (const t of win.tabs(v)) {
                if (t.model.kind === "person" || t.model.kind === "group") n += 1;
            }
        }
        return n;
    }
    // Both groups' pages are laid out (a group whose shown tab is a page has no chat to wait for).
    function ready2(): bool {
        const vs = win.views();
        for (const v of vs) {
            if (win.tabs(v).length === 0) return false;
            if (!v.detailsShown && (!v.page.open || v.page.chatModel.loading)) return false;
        }
        return vs.length === 2;
    }
    // A member of the group page that is not the account itself.
    function otherMember(): string {
        // (Row 0 is "You" when the account is a member.)
        return App.groupPreview.rowCount() > 1 ? App.groupPreview.userAt(1) : "";
    }
    function lp(): Item {
        return win.pageStack.get(0);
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
    // The tab buttons of a group in order, whole only when they match the model.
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
    function shownConv(view: Item): real {
        for (const t of win.tabs(view)) {
            if (t.model.active) return t.model.conversationId;
        }
        return 0;
    }
    function titleOf(tab: Item): Item {
        return win.find(tab, c => c.objectName === "tabTitle");
    }
    function closeOf(tab: Item): Item {
        return win.find(tab, c => c.objectName === "tabClose");
    }
    function accentOf(view: Item): Item {
        for (const t of win.tabs(view)) {
            if (t.accent.visible) return t.accent;
        }
        return null;
    }
    // The shown tab carries the style's line (`lined`; `plain` switches the desktop style's "selected" look off).
    function lineOf(view: Item): bool {
        for (const t of win.tabs(view)) {
            if (t.model.active) return t.lined === true;
        }
        return false;
    }
    // The Tab stops of the group's head: from the stop BEFORE the row (one Shift+Tab from the row's key tab) forward
    // to the composer's attach button: the presses, and how many stops were tabs of the row. (The composer's text
    // area keeps a forward Tab and the page's chain has no way round to the head, so a whole cycle cannot be walked.)
    function cycle(view: Item): var {
        view.keyTab.forceActiveFocus(Qt.TabFocusReason);
        win.back();
        const before = win.focusedName();
        let n = 0;
        let rows = 0;
        while (n < 60 && win.focusedName() !== "attachButton") {
            win.key(Qt.Key_Tab);
            n += 1;
            if (win.focusedName().startsWith("tab-")) rows += 1;
        }
        return { n: n, rows: rows, before: before };
    }
    function back(): void {
        if (!win.ev.keyClick(Qt.Key_Backtab, Qt.ShiftModifier, -1)) win.fail("the key event was not delivered");
    }
    function focusedName(): string {
        return win.activeFocusItem?.objectName ?? "(none)";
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
    // How many of Kirigami's toolbar buttons below `item` have menu entries and no menu yet (the menu's incubation
    // waits: `PrivateActionToolButton.qml`).
    function pendingMenus(item: Item): int {
        let n = 0;
        if (item.menuComponent !== undefined && item.menuActions !== undefined && item.menuActions.length > 0 && item.menu === null) n += 1;
        for (const child of item.children) n += win.pendingMenus(child);
        return n;
    }
    // Every tab a group's Repeater made is in its bar (the Container's model) and placed by the bar's shown list. In the
    // desktop style a tab made after the bar was complete (a tab opened in that group, the narrow row's model) stayed out
    // of it: not drawn, `currentIndex` -1 (L7b; `GroupView.qml` moves the Repeater into the shown list). The `*-kde`
    // cases run in that style; Qt's default style never lost one.
    function barProblem(): string {
        for (const v of win.views()) {
            const bar = win.find(v, c => c.objectName === "tabBar-" + v.groupId);
            if (bar === null) continue;
            const host = bar.contentItem?.contentItem ?? null;
            const inBar = [];
            for (let i = 0; i < bar.contentModel.count; ++i) inBar.push(bar.contentModel.get(i));
            for (let i = 0; i < v.tabButtons.count; ++i) {
                const t = v.tabButtons.itemAt(i);
                if (t === null) continue;
                if (inBar.indexOf(t) < 0 || t.parent !== host) {
                    return "group " + v.groupId + ": " + t.objectName + " (" + (i + 1) + " of " + v.tabButtons.count
                        + ") is not in its tab bar (" + bar.contentModel.count + " there"
                        + (t.parent === host ? "" : ", placed outside the bar's list") + ")";
                }
            }
        }
        return "";
    }
    // The delegate of message `msg` on screen in `page`'s timeline, else null (the rows are scrolled through, one a tick).
    function delegateOf(page: Item, msg: real): var {
        const d = page.timeline.delegateFor(msg);
        if (d !== null) return d;
        const list = page.timeline.rowList;
        if (list.count > 0) {
            list.positionViewAtIndex(win.scan % list.count, ListView.Center);
            win.scan += 1;
        }
        return null;
    }
    // The picture block of a delegate (a photo, a model's bubble), or null.
    function picBlock(d: var): var {
        if (d === null) return null;
        for (const b of d.blockItems()) {
            if (b.picW !== undefined && b.mediaAction !== undefined) return b;
        }
        return null;
    }
    function clickWin(x: real, y: real): void {
        const p = win.contentItem.mapFromItem(null, x, y);
        if (!win.ev.mouseClick(win.contentItem, p.x, p.y, Qt.LeftButton, Qt.NoModifier, -1)) win.fail("the window took no mouse event");
    }
    // A real click in the middle of a block's picture, when it lies inside its timeline.
    function clickPicture(b: var, page: Item): bool {
        const at = b.mapToItem(null, b.picX + b.picW / 2, b.picY + b.picH / 2);
        const room = page.timeline.mapToItem(null, 0, 0);
        if (at.y < room.y + 4 || at.y > room.y + page.timeline.height - 4) return false;
        win.clickWin(at.x, at.y);
        return true;
    }
    // The window's rectangle of an item.
    function rectIn(item: Item): var {
        const p = item.mapToItem(null, 0, 0);
        return { x: Math.round(p.x), y: Math.round(p.y), w: Math.round(item.width), h: Math.round(item.height) };
    }
    // The viewer item is in `view`'s page area, whole and shown, and the keyboard is in it.
    function viewerIn(view: Item): string {
        const v = win.imageViewer ?? win.modelViewer;
        if (v === null || !v.opened || !v.visible) return "the viewer item is not shown";
        if (v.parent !== view.viewerHost) return "the viewer is not in the group's page area";
        if (!win.same(win.rectIn(v), win.rectIn(view.viewerHost))) return "the viewer is not the page area's size: " + JSON.stringify(win.rectIn(v)) + " " + JSON.stringify(win.rectIn(view.viewerHost));
        if (!win.viewerTab.inside(win.activeFocusItem, v)) return "the keyboard is not in the viewer: " + win.focusedName();
        return "";
    }
    // A word typed key by key into the side field (letters only; the keyboard is put there first).
    function typeSide(word: string): void {
        win.lp().searchField.forceActiveFocus(Qt.TabFocusReason);
        for (const c of word) win.key(Qt.Key_A + c.charCodeAt(0) - 97);
    }
    function sideButton(name: string): var {
        return win.find(win.lp(), c => c.objectName === name && c.visible);
    }
    function searchPanel(): var {
        return win.searchTab.panel;
    }
    // The Search tab's content is in `view`'s page area, whole, shown.
    function searchIn(view: Item): string {
        const p = win.searchPanel();
        if (p === null || !p.visible) return "the Search tab's content is not shown";
        if (p.parent !== view.searchHost) return "the content is not in the group's page area";
        if (!win.same(win.rectIn(p), win.rectIn(view.searchHost))) return "the content is not the page area's size";
        return "";
    }
    function same(a: var, b: var): bool {
        return JSON.stringify(a) === JSON.stringify(b);
    }
    function begin(): bool {
        if (!win.started || !App.hasAccounts || App.conversationAt(6) === 0) return false;
        win.ev = Qt.createQmlObject("import QtTest\nTestEvent {}", win.contentItem, "tabs_win_ui_events.qml");
        const ids = [];
        for (let i = 0; i < 8 && ids.length < 3; ++i) {
            const id = App.conversationAt(i);
            if (id !== win.timerConv) ids.push(id);
        }
        win.first = ids[0];
        win.second = ids[1];
        win.third = ids[2];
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
        if (win.step !== "start") {
            // A tab may be on its way in for a turn; one that stays out for five ticks is lost.
            const lost = win.barProblem();
            win.barBad = lost === "" ? 0 : win.barBad + 1;
            if (win.barBad > 5) return win.fail(lost);
        }
        const vs = win.views();
        const left = vs.length > 0 ? vs[0] : null;
        const right = vs.length > 1 ? vs[1] : null;
        switch (win.step) {
        case "start":
            if (!win.begin()) return win.later("the list");
            if (win.kase === "restore-tabs") {
                win.next("rt-wait");
            } else if (win.kase === "preview") {
                win.next("pv-start");
            } else if (win.kase === "settings") {
                win.openConversation(win.first);
                win.next("st-open");
            } else if (win.kase === "details") {
                win.next("dt-open");
            } else if (win.kase === "viewer") {
                win.next("vw-open");
            } else if (win.kase === "search") {
                win.openConversation(win.first);
                win.next("se-open");
            } else if (win.kase === "tab-keys" || win.kase === "group-keys" || win.kase === "close-keys") {
                win.openConversation(win.first);
                win.next(win.kase === "tab-keys" ? "tk-open" : win.kase === "group-keys" ? "gk-open" : "ck-open");
            } else if (win.kase === "row-keys") {
                win.openConversation(win.first);
                win.next("rk-open");
            } else {
                win.openConversation(win.first);
                win.next(win.kase === "same-page" ? "sp-open" : win.kase === "close" ? "cl-open" : win.kase === "focus-tab" ? "ft-open" : "un-open");
            }
            return;

        // ---- same-page ----
        case "sp-open": {
            if (!win.ready(1)) return win.later("the first chat");
            const t = win.tabs(left)[0];
            if (win.tabs(left).length !== 1 || !t.model.preview) return win.fail("one preview tab");
            if (!left.clip) return win.fail("the group view clips its children");
            if (win.titleOf(t).font.italic !== true) return win.fail("a preview title is italic");
            win.doubleClick(t);
            win.next("sp-pinned");
            return;
        }
        case "sp-pinned":
            if (win.tabs(left)[0].model.preview) {
                if (win.waits % 20 === 5) win.doubleClick(win.tabs(left)[0]);
                return win.later("a double click pins the preview");
            }
            if (win.titleOf(win.tabs(left)[0]).font.italic === true) return win.later("the pinned title is upright");
            App.layout.openChat(win.second, false, "focused");
            win.next("sp-two");
            return;
        case "sp-two":
            if (!win.ready(1) || win.tabs(left).length !== 2 || left.page.chatModel.conversationId !== win.second) return win.later("two tabs, the second shown");
            win.pageObj = left.page;
            win.click(win.area(left.page), 10, 10);
            win.next("sp-type2");
            return;
        case "sp-type2":
            if (!win.area(left.page).activeFocus) {
                if (win.waits % 10 === 3) win.click(win.area(left.page), 10, 10);
                return win.later("the composer has the keyboard");
            }
            win.key(Qt.Key_A);
            win.key(Qt.Key_B);
            if (win.area(left.page).text !== "ab") return win.fail("typed text lands in the composer: " + win.area(left.page).text);
            win.click(win.tabFor(left, win.first), win.tabFor(left, win.first).width * 0.4, 10);
            win.next("sp-first");
            return;
        case "sp-first":
            if (left.page.chatModel.conversationId !== win.first || win.area(left.page).text !== "") return win.later("the first chat shows with its own empty draft: " + win.area(left.page).text);
            if (left.page !== win.pageObj || win.views().length !== 1 || win.views()[0].page !== win.pageObj) return win.fail("the SAME ChatPage object serves both tabs");
            if (win.shownConv(left) !== win.first || win.tabFor(left, win.second).model.active) return win.fail("one activation: only the first tab is the active one");
            win.click(win.area(left.page), 10, 10);
            win.next("sp-type1");
            return;
        case "sp-type1":
            if (!win.area(left.page).activeFocus) {
                if (win.waits % 10 === 3) win.click(win.area(left.page), 10, 10);
                return win.later("the composer has the keyboard");
            }
            win.key(Qt.Key_X);
            win.key(Qt.Key_Y);
            if (win.area(left.page).text !== "xy") return win.fail("typed text: " + win.area(left.page).text);
            win.click(win.tabFor(left, win.second), win.tabFor(left, win.second).width * 0.4, 10);
            win.next("sp-second");
            return;
        case "sp-second":
            if (left.page.chatModel.conversationId !== win.second || win.area(left.page).text !== "ab") return win.later("the second chat comes back with its draft: " + win.area(left.page).text);
            if (left.page !== win.pageObj || App.layout.groupCount !== 1 || win.shownConv(left) !== win.second) return win.fail("still the same page, one group, the second tab active");
            win.click(win.tabFor(left, win.first), win.tabFor(left, win.first).width * 0.4, 10);
            win.next("sp-back");
            return;
        case "sp-back":
            if (left.page.chatModel.conversationId !== win.first || win.area(left.page).text !== "xy") return win.later("the first draft stays: " + win.area(left.page).text);
            return win.done();

        // ---- preview ----
        case "pv-start": {
            const row = win.rowOfConversation(win.first);
            if (row === null) return win.later("the row of the first chat");
            win.click(row, row.width / 2, row.height / 2);
            win.next("pv-1");
            return;
        }
        case "pv-1": {
            if (!win.ready(1) || win.tabs(left).length !== 1) return win.later("the first chat as a tab");
            const t = win.tabs(left)[0];
            if (t.model.conversationId !== win.first || !t.model.preview || win.titleOf(t).font.italic !== true) return win.fail("a click on a row opens a preview tab with an italic title");
            const row = win.rowOfConversation(win.second);
            if (row === null) return win.later("the row of the second chat");
            win.click(row, row.width / 2, row.height / 2);
            win.next("pv-2");
            return;
        }
        case "pv-2": {
            if (win.convs(left).length !== 1 || win.convs(left)[0] !== win.second) return win.later("the preview is replaced: " + JSON.stringify(win.convs(left)));
            const t = win.tabs(left)[0];
            if (!t.model.preview) return win.fail("the replacing tab is a preview");
            win.doubleClick(t);
            win.next("pv-3");
            return;
        }
        case "pv-3": {
            const t = win.tabs(left)[0];
            if (t.model.preview) {
                if (win.waits % 20 === 5) win.doubleClick(t);
                return win.later("a double click pins the preview");
            }
            if (win.titleOf(t).font.italic === true) return win.later("the pinned title is upright");
            const row = win.rowOfConversation(win.third);
            if (row === null) return win.later("the row of the third chat");
            win.click(row, row.width / 2, row.height / 2);
            win.next("pv-4");
            return;
        }
        case "pv-4": {
            if (!win.same(win.convs(left), [win.second, win.third])) return win.later("the new preview stands beside the pinned tab: " + JSON.stringify(win.convs(left)));
            const ts = win.tabs(left);
            if (ts[0].model.preview || !ts[1].model.preview || !ts[1].model.active) return win.fail("the pinned tab stays, the third is the shown preview");
            win.click(win.area(left.page), 10, 10);
            win.next("pv-5");
            return;
        }
        case "pv-5":
            if (!win.area(left.page).activeFocus) {
                if (win.waits % 10 === 3) win.click(win.area(left.page), 10, 10);
                return win.later("the composer has the keyboard");
            }
            win.key(Qt.Key_A);
            win.next("pv-6");
            return;
        case "pv-6": {
            const t = win.tabFor(left, win.third);
            if (t.model.preview || win.titleOf(t).font.italic === true) return win.later("typing pins the preview tab");
            if (win.convs(left).length !== 2) return win.fail("typing adds no tab");
            const row = win.rowOfConversation(win.first);
            if (row === null) return win.later("the row of the first chat");
            win.click(row, row.width / 2, row.height / 2);
            win.next("pv-7");
            return;
        }
        case "pv-7": {
            if (!win.same(win.convs(left), [win.second, win.third, win.first])) return win.later("a new preview stands beside the typed tab: " + JSON.stringify(win.convs(left)));
            const ts = win.tabs(left);
            if (ts[1].model.preview || !ts[2].model.preview) return win.fail("the typed tab stays, the first is the new preview");
            // The typed tab closes; opening it again restores its draft and is still a preview.
            win.click(win.closeOf(ts[1]), 5, 5);
            win.next("pv-8");
            return;
        }
        case "pv-8": {
            if (win.tabFor(left, win.third) !== null) return win.later("the typed tab closes");
            const row = win.rowOfConversation(win.third);
            if (row === null) return win.later("the row of the third chat");
            win.click(row, row.width / 2, row.height / 2);
            win.next("pv-9");
            return;
        }
        case "pv-9": {
            const t = win.tabFor(left, win.third);
            if (t === null || !t.model.active || left.page.chatModel.conversationId !== win.third) return win.later("the third chat shows again");
            if (win.area(left.page).text !== "a") return win.later("its draft comes back: " + win.area(left.page).text);
            if (!t.model.preview || win.titleOf(t).font.italic !== true) return win.fail("showing a tab with a saved draft keeps it a preview");
            // Files added to the composer are an edit too.
            left.page.composerModel.addFile("file:///etc/os-release");
            win.next("pv-10");
            return;
        }
        case "pv-10": {
            const t = win.tabFor(left, win.third);
            if (t.model.preview || win.titleOf(t).font.italic === true) return win.later("adding a file pins the preview tab");
            return win.done();
        }

        // ---- row-keys ----
        case "rk-open":
            if (!win.ready(1) || win.tabs(left).length !== 1) return win.later("the first chat");
            App.layout.pin(win.tabs(left)[0].model.tabId);
            App.layout.openChat(win.second, false, "focused");
            win.next("rk-2");
            return;
        case "rk-2":
            if (win.tabs(left).length !== 2) return win.later("two tabs");
            App.layout.openChat(win.third, true, "focused");
            win.next("rk-3");
            return;
        case "rk-3": {
            const ts = win.tabs(left);
            if (ts.length !== 3 || !win.ready(1) || win.shownConv(left) !== win.third) return win.later("three tabs, the third shown");
            if (ts[0].model.preview || ts[1].model.preview || !ts[2].model.preview) return win.fail("the third is the preview, the others pinned");
            left.keyTab.forceActiveFocus(Qt.TabFocusReason);
            left.keyTab.forceActiveFocus(Qt.TabFocusReason);
            const c = win.cycle(left);
            if (c.rows !== 1) return win.fail("the row is one Tab stop with three tabs: " + c.rows + " in " + c.n + " presses from " + c.before);
            if (c.n >= 60 || c.before.startsWith("tab-")) return win.fail("the walk from the stop before the row to the composer: " + c.n + " presses from " + c.before);
            win.cycle1 = c.n;
            const more = [];
            for (let i = 0; i < 12 && more.length < 2; ++i) {
                const id = App.conversationAt(i);
                if (id !== win.timerConv && id !== win.first && id !== win.second && id !== win.third) more.push(id);
            }
            App.layout.openChat(more[0], false, "focused");
            App.layout.openChat(more[1], false, "focused");
            win.next("rk-4");
            return;
        }
        case "rk-4": {
            if (win.tabs(left).length !== 5 || !win.ready(1)) return win.later("five tabs");
            const c = win.cycle(left);
            if (c.rows !== 1 || c.n !== win.cycle1) return win.fail("the cycle does not grow with the tabs: " + c.n + " presses, " + c.rows + " tab stops, was " + win.cycle1);
            // The row's one stop is the SHOWN tab: Tab from the stop before it lands there.
            left.keyTab.forceActiveFocus(Qt.TabFocusReason);
            win.back();
            win.key(Qt.Key_Tab);
            const shown = win.tabs(left).findIndex(t => t.model.active);
            if (win.activeFocusItem !== win.tabs(left)[shown]) return win.fail("the Tab stop is the shown tab: " + win.focusedName());
            win.shownBefore = win.shownConv(left);
            win.key(Qt.Key_Left);
            if (win.activeFocusItem !== win.tabs(left)[shown - 1]) return win.fail("Left goes to the previous tab: " + win.focusedName());
            if (win.shownConv(left) !== win.shownBefore || App.timeline !== left.page.chatModel) return win.fail("an arrow shows no tab");
            win.key(Qt.Key_Home);
            if (win.activeFocusItem !== win.tabs(left)[0]) return win.fail("Home goes to the first tab: " + win.focusedName());
            win.key(Qt.Key_Left);
            if (win.activeFocusItem !== win.tabs(left)[0]) return win.fail("no wrap-around before the first tab");
            win.key(Qt.Key_End);
            if (win.activeFocusItem !== win.tabs(left)[4]) return win.fail("End goes to the last tab: " + win.focusedName());
            win.key(Qt.Key_Right);
            if (win.activeFocusItem !== win.tabs(left)[4]) return win.fail("no wrap-around after the last tab");
            win.key(Qt.Key_Home);
            win.key(Qt.Key_Right);
            if (win.activeFocusItem !== win.tabs(left)[1]) return win.fail("Right goes to the next tab: " + win.focusedName());
            if (win.shownConv(left) !== win.shownBefore) return win.fail("arrows show no tab");
            win.wantConv = win.tabs(left)[1].model.conversationId;
            win.key(Qt.Key_Space);
            win.next("rk-5");
            return;
        }
        case "rk-5": {
            if (win.shownConv(left) !== win.wantConv) return win.later("Space shows the focused tab");
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard (in " + win.focusedName() + ")");
            // Return (a stand-in event) shows the tab the keyboard is on, as a click does.
            const t = win.tabs(left)[2];
            t.forceActiveFocus(Qt.TabFocusReason);
            const ret = { isAutoRepeat: false, accepted: false, key: Qt.Key_Return, modifiers: Qt.NoModifier };
            t.pressKey(ret);
            if (!ret.accepted) return win.fail("Return on a tab is taken");
            win.wantConv = t.model.conversationId;
            win.next("rk-6");
            return;
        }
        case "rk-6": {
            if (win.shownConv(left) !== win.wantConv) return win.later("Return shows the focused tab");
            // A mirrored window: Left is the NEXT tab.
            win.LayoutMirroring.enabled = true;
            win.LayoutMirroring.childrenInherit = true;
            win.tabs(left)[2].forceActiveFocus(Qt.TabFocusReason);
            win.key(Qt.Key_Left);
            if (win.activeFocusItem !== win.tabs(left)[3]) return win.fail("mirrored: Left goes to the next tab: " + win.focusedName());
            win.key(Qt.Key_Right);
            if (win.activeFocusItem !== win.tabs(left)[2]) return win.fail("mirrored: Right goes to the previous tab: " + win.focusedName());
            win.LayoutMirroring.enabled = false;
            // A held key: a stand-in auto-repeat of an arrow is taken and moves nothing, one of Tab is left alone.
            const rep = { isAutoRepeat: true, accepted: false, key: Qt.Key_Right, modifiers: Qt.NoModifier };
            win.tabs(left)[2].pressKey(rep);
            if (!rep.accepted || win.activeFocusItem !== win.tabs(left)[2]) return win.fail("a repeat of Right is taken and moves nothing");
            const tab = { isAutoRepeat: true, accepted: false, key: Qt.Key_Tab, modifiers: Qt.NoModifier };
            win.tabs(left)[2].pressKey(tab);
            if (tab.accepted) return win.fail("a repeat of Tab is left alone");
            return win.done();
        }

        // ---- close ----
        case "cl-open":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.second, false, "focused");
            win.next("cl-2");
            return;
        case "cl-2":
            if (win.tabs(left).length !== 2) return win.later("two tabs");
            App.layout.openChat(win.third, false, "focused");
            win.next("cl-3");
            return;
        case "cl-3": {
            if (win.tabs(left).length !== 3 || win.shownConv(left) !== win.third) return win.later("three tabs, the third shown");
            const t = win.tabFor(left, win.second);
            win.click(t, t.width * 0.4, 10);
            win.next("cl-4");
            return;
        }
        case "cl-4": {
            if (win.shownConv(left) !== win.second) return win.later("the second tab is shown");
            const t = win.tabFor(left, win.second);
            const btn = win.closeOf(t);
            const want = "Close " + win.titleOf(t).text;
            if (btn.Accessible.name !== want) return win.fail("the close button's accessible name: " + btn.Accessible.name + " / " + want);
            win.click(btn, btn.width / 2, btn.height / 2);
            win.next("cl-5");
            return;
        }
        case "cl-5": {
            if (win.tabs(left).length !== 2) return win.later("the close button closes the tab");
            if (win.shownConv(left) !== win.third || left.page.chatModel.conversationId !== win.third) return win.later("the most recently used tab is shown (the third)");
            // Design §4: the keyboard goes to the composer of the tab that becomes active, not to the list.
            if (!win.area(left.page).activeFocus || win.lp().conversations.activeFocus) return win.later("the composer of the tab that became active has the keyboard");
            const t = win.tabFor(left, win.first);
            if (t === null) return win.fail("the first tab is still there");
            win.clickMiddle(t);
            win.next("cl-6");
            return;
        }
        case "cl-6":
            if (!win.same(win.convs(left), [win.third])) return win.later("a middle click closes the tab: " + JSON.stringify(win.convs(left)));
            if (!win.area(left.page).activeFocus) return win.later("the remaining tab's composer has the keyboard after a middle click");
            // The engine incubates nothing by itself from here to `cl-7c`: the menu Kirigami's toolbar of the new group
            // starts to make stays pending, and the group is closed while it waits (what a load did by chance; the
            // incubation then read the deleted button and the app died by SIGSEGV, `cpp/incubation.h`).
            if (!App.holdIncubation(win, true)) return win.fail("the incubations could not be held");
            App.layout.openChat(win.second, false, "beside");
            win.next("cl-7");
            return;
        case "cl-7": {
            if (!win.ready(2)) return win.later("two groups");
            if (win.pendingMenus(right.toolbar) === 0) return win.later("a menu of the new group's toolbar waits to be made");
            const btn = win.closeOf(win.tabs(right)[0]);
            win.click(btn, btn.width / 2, btn.height / 2);
            win.next("cl-7b");
            return;
        }
        case "cl-7b":
            if (App.layout.groupCount !== 1 || win.views().length !== 1) return win.later("the group goes with its last tab, its menu still waiting");
            win.next("cl-7c");
            return;
        case "cl-7c":
            // A tick later the closed group is deleted; the release makes every pending incubation now.
            if (!App.holdIncubation(win, false)) return win.fail("the held incubations could not be let go");
            win.next("cl-8");
            return;
        case "cl-8":
            if (App.layout.groupCount !== 1 || win.views().length !== 1) return win.later("the group goes with its last tab");
            if (win.views()[0].width < win.workbench.width - 2) return win.later("the other group takes the whole width: " + win.views()[0].width + " of " + win.workbench.width);
            if (App.layout.focusedGroup !== win.views()[0].groupId || !win.ready(1)) return win.later("the other group is focused");
            // A group went with its last tab: the group that takes the focus gives its composer the keyboard.
            if (!win.area(win.views()[0].page).activeFocus || win.lp().conversations.activeFocus) return win.later("the other group's composer has the keyboard");
            {
                const btn = win.closeOf(win.tabs(win.views()[0])[0]);
                win.click(btn, btn.width / 2, btn.height / 2);
            }
            win.next("cl-9");
            return;
        case "cl-9":
            if (App.timeline.conversationId !== 0) return win.later("the last chat closes");
            if (App.layout.groupCount !== 1 || win.pageStack.depth !== 2 || win.tabs(win.views()[0]).length !== 0) return win.fail("the last group stays, empty");
            if (!win.lp().conversations.activeFocus) return win.later("the keyboard is on the list");
            return win.done();

        // ---- focus-tab ----
        case "ft-open":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.second, false, "beside");
            win.next("ft-2");
            return;
        case "ft-2":
            if (!win.ready(2)) return win.later("two groups");
            App.layout.openChat(win.third, false, "g:" + left.groupId);
            win.next("ft-3");
            return;
        case "ft-3":
            if (win.tabs(left).length !== 2 || win.shownConv(left) !== win.third || !win.ready(2)) return win.later("the left group has two tabs");
            App.layout.focus(right.groupId);
            win.next("ft-4");
            return;
        case "ft-4": {
            if (App.layout.focusedGroup !== right.groupId || win.accentOf(right) === null) return win.later("the right group is focused");
if (!win.lineOf(right) || win.lineOf(left)) return win.fail("only the focused group's shown tab has the style's line: " + win.lineOf(right) + " " + win.lineOf(left));
            const t = win.tabFor(left, win.first);
            win.click(t, t.width * 0.4, 10);
            win.next("ft-5");
            return;
        }
        case "ft-5":
            if (App.layout.focusedGroup !== left.groupId) return win.later("a click on a tab of the other group focuses it");
            if (win.accentOf(left) === null || win.accentOf(right) !== null) return win.later("the accent line moves to the left group");
            if (!win.lineOf(left) || win.lineOf(right)) return win.later("the style's line moves with it");
            if (App.timeline !== left.page.chatModel || win.activeChat !== left.page) return win.fail("App.timeline follows the focused group");
            if (win.shownConv(left) !== win.first) return win.later("the clicked tab is shown");
            if (!win.area(left.page).activeFocus) return win.later("the keyboard lands in the left composer (in " + win.activeFocusItem + ")");
            {
                const t = win.tabs(right)[0];
                win.click(t, t.width * 0.4, 10);
            }
            win.next("ft-6");
            return;
        case "ft-6":
            if (App.layout.focusedGroup !== right.groupId) return win.later("a click on the shown tab of the other group focuses it");
            if (App.timeline !== right.page.chatModel || win.accentOf(right) === null || win.accentOf(left) !== null) return win.later("timeline and accent follow");
            if (!win.area(right.page).activeFocus) return win.later("the keyboard lands in the right composer (in " + win.activeFocusItem + ")");
            return win.done();

        // ---- tab-keys ----
        case "tk-open":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.first, false, "focused");
            App.layout.openChat(win.second, false, "focused");
            App.layout.openChat(win.third, false, "focused");
            win.next("tk-three");
            return;
        case "tk-three":
            if (!win.ready(1) || win.tabs(left).length !== 3 || win.shownConv(left) !== win.third) return win.later("three tabs, the third shown");
            if (!win.same(win.convs(left), [win.first, win.second, win.third])) return win.fail("the row order " + JSON.stringify(win.convs(left)));
            win.click(win.area(left.page), 10, 10);
            win.next("tk-flip1");
            return;
        case "tk-flip1":
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            win.quickTab();
            win.next("tk-flip1-shown");
            return;
        case "tk-flip1-shown":
            // (A quick Ctrl+Tab: press and release at once.)
            if (win.shownConv(left) !== win.second) return win.later("Ctrl+Tab shows the second most recent tab: " + win.shownConv(left));
            if (win.tabSwitch.visible) return win.later("the switcher closes at the release");
            if (!win.area(left.page).activeFocus || left.page.chatModel.conversationId !== win.second) return win.later("the composer of the shown chat has the keyboard (in " + win.activeFocusItem + ")");
            win.quickTab();
            win.next("tk-flip2");
            return;
        case "tk-flip2":
            if (win.shownConv(left) !== win.third) return win.later("Ctrl+Tab again flips back: " + win.shownConv(left));
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            // The recently used order now: third, second, first. Ctrl held, Tab twice: two back.
            win.ctrlTab(false);
            win.next("tk-held");
            return;
        case "tk-held":
            if (!win.tabSwitch.opened) return win.later("the switcher opens at the first Ctrl+Tab: visible " + win.tabSwitch.visible + ", keys " + win.tabKeys + ", focus " + win.activeFocusItem);
            if (!win.same(win.switcherTitles(), win.titlesOf(left, [win.third, win.second, win.first]))) return win.fail("the switcher's rows in recently-used order: " + JSON.stringify(win.switcherTitles()));
            if (win.tabSwitch.selected !== 1) return win.fail("the second row is chosen: " + win.tabSwitch.selected);
            if (win.shownConv(left) !== win.third) return win.fail("nothing is shown before the release");
            if (win.tabSwitch.list.Accessible.name === "" || win.tabSwitch.list.itemAtIndex(0).Accessible.name === "") return win.fail("the switcher and its rows have accessible names");
            win.press(Qt.Key_Tab, Qt.ControlModifier);
            win.release(Qt.Key_Tab, Qt.NoModifier);
            win.next("tk-held-2");
            return;
        case "tk-held-2":
            if (win.tabSwitch.selected !== 2) return win.later("a second Tab moves the choice down");
            win.release(Qt.Key_Control, Qt.NoModifier);
            win.next("tk-back2");
            return;
        case "tk-back2":
            if (win.shownConv(left) !== win.first) return win.later("the release shows the tab two back: " + win.shownConv(left));
            if (win.tabSwitch.visible || !win.area(left.page).activeFocus) return win.later("the switcher is gone and the composer has the keyboard");
            // Order now: first, third, second. Escape cancels.
            win.ctrlTab(false);
            win.next("tk-esc");
            return;
        case "tk-esc":
            if (!win.tabSwitch.opened) return win.later("the switcher");
            if (!win.same(win.switcherTitles(), win.titlesOf(left, [win.first, win.third, win.second]))) return win.fail("the rows after the move: " + JSON.stringify(win.switcherTitles()));
            win.keyWith(Qt.Key_Escape, Qt.NoModifier);
            win.next("tk-esc-done");
            return;
        case "tk-esc-done":
            if (win.tabSwitch.visible) return win.later("Escape closes the switcher");
            win.release(Qt.Key_Control, Qt.NoModifier);
            win.next("tk-esc-held");
            return;
        case "tk-esc-held":
            win.waits += 1;
            if (win.waits < 8) return;
            if (win.shownConv(left) !== win.first) return win.fail("Escape left the shown tab alone: " + win.shownConv(left));
            if (!win.area(left.page).activeFocus) return win.fail("the composer has the keyboard after Escape (in " + win.activeFocusItem + ")");
            // Backward: Ctrl+Shift+Tab chooses the least recently used tab (second).
            win.ctrlTab(true);
            win.next("tk-back-open");
            return;
        case "tk-back-open":
            if (!win.tabSwitch.opened) return win.later("the switcher (backward)");
            if (win.tabSwitch.selected !== 2) return win.fail("Ctrl+Shift+Tab chooses the last row: " + win.tabSwitch.selected);
            win.click(win.tabSwitch.list.itemAtIndex(1), 20, 8);
            win.next("tk-clicked");
            return;
        case "tk-clicked":
            // The click shows the row's tab (the recently used order was first, third, second: row 1 is the third).
            if (win.shownConv(left) !== win.third) return win.later("a click on a row shows that tab: " + win.shownConv(left));
            if (win.tabSwitch.visible || !win.area(left.page).activeFocus) return win.later("the switcher is gone and the composer has the keyboard");
            win.release(Qt.Key_Control, Qt.NoModifier);
            win.next("tk-place");
            return;
        case "tk-place":
            // Row order: first, second, third; the third is shown.
            win.keyWith(Qt.Key_PageDown, Qt.ControlModifier);
            win.next("tk-pgdn");
            return;
        case "tk-pgdn":
            if (win.shownConv(left) !== win.first) return win.later("Ctrl+PgDn goes round to the first tab: " + win.shownConv(left));
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            win.keyWith(Qt.Key_PageDown, Qt.ControlModifier);
            win.next("tk-pgdn2");
            return;
        case "tk-pgdn2":
            if (win.shownConv(left) !== win.second) return win.later("Ctrl+PgDn goes to the next tab: " + win.shownConv(left));
            win.keyWith(Qt.Key_PageUp, Qt.ControlModifier);
            win.next("tk-pgup");
            return;
        case "tk-pgup":
            if (win.shownConv(left) !== win.first) return win.later("Ctrl+PgUp goes to the previous tab: " + win.shownConv(left));
            win.keyWith(Qt.Key_PageUp, Qt.ControlModifier);
            win.next("tk-pgup2");
            return;
        case "tk-pgup2":
            if (win.shownConv(left) !== win.third) return win.later("Ctrl+PgUp goes round to the last tab: " + win.shownConv(left));
            win.keyWith(Qt.Key_1, Qt.AltModifier);
            win.next("tk-alt1");
            return;
        case "tk-alt1":
            if (win.shownConv(left) !== win.first) return win.later("Alt+1 shows the first tab: " + win.shownConv(left));
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            win.keyWith(Qt.Key_9, Qt.AltModifier);
            win.next("tk-alt9");
            return;
        case "tk-alt9":
            if (win.shownConv(left) !== win.third) return win.later("Alt+9 shows the last tab: " + win.shownConv(left));
            win.keyWith(Qt.Key_2, Qt.AltModifier);
            win.next("tk-alt2");
            return;
        case "tk-alt2":
            if (win.shownConv(left) !== win.second) return win.later("Alt+2 shows the second tab: " + win.shownConv(left));
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            // The keys work with the keyboard on the tab row too.
            left.focusTabAt(2);
            win.next("tk-onrow");
            return;
        case "tk-onrow":
            if (!win.focusedName().startsWith("tab-")) return win.later("the keyboard is on the tab row");
            win.keyWith(Qt.Key_PageUp, Qt.ControlModifier);
            win.next("tk-onrow2");
            return;
        case "tk-onrow2":
            if (win.shownConv(left) !== win.first) return win.later("Ctrl+PgUp works from the tab row: " + win.shownConv(left));
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            return win.done();

        // ---- group-keys ----
        case "gk-open":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.second, false, "beside");
            win.next("gk-2");
            return;
        case "gk-2":
            if (!win.ready(2)) return win.later("two groups");
            App.layout.openChat(win.third, false, "g:" + left.groupId);
            win.next("gk-3");
            return;
        case "gk-3":
            if (win.tabs(left).length !== 2 || win.shownConv(left) !== win.third || !win.ready(2)) return win.later("the left group has two tabs");
            win.keyWith(Qt.Key_1, Qt.ControlModifier);
            win.next("gk-ctrl1");
            return;
        case "gk-ctrl1":
            if (App.layout.focusedGroup !== left.groupId) return win.later("Ctrl+1 focuses the first group");
            if (App.timeline !== left.page.chatModel || !win.area(left.page).activeFocus) return win.later("App.timeline follows and the composer has the keyboard");
            win.keyWith(Qt.Key_2, Qt.ControlModifier);
            win.next("gk-ctrl2");
            return;
        case "gk-ctrl2":
            if (App.layout.focusedGroup !== right.groupId) return win.later("Ctrl+2 focuses the second group");
            if (App.timeline !== right.page.chatModel || !win.area(right.page).activeFocus) return win.later("App.timeline follows and the composer has the keyboard");
            // One tab in the focused group: Ctrl+3 does nothing.
            win.keyWith(Qt.Key_3, Qt.ControlModifier);
            win.next("gk-none");
            return;
        case "gk-none":
            win.waits += 1;
            if (win.waits < 10) return;
            if (App.layout.groupCount !== 2) return win.fail("Ctrl+3 with one tab made a group");
            win.keyWith(Qt.Key_1, Qt.ControlModifier);
            win.next("gk-ctrl1b");
            return;
        case "gk-ctrl1b":
            if (App.layout.focusedGroup !== left.groupId) return win.later("Ctrl+1 focuses the first group");
            // Two tabs there: Ctrl+3 makes a third group with the shown tab.
            win.keyWith(Qt.Key_3, Qt.ControlModifier);
            win.next("gk-three");
            return;
        case "gk-three":
            if (App.layout.groupCount !== 3 || win.views().length !== 3 || !win.ready(3)) return win.later("Ctrl+3 makes a third group");
            if (App.layout.focusedGroup !== win.views()[2].groupId || App.timeline.conversationId !== win.third) return win.fail("the new group is focused and shows the active tab");
            if (win.tabs(win.views()[0]).length !== 1 || !win.area(win.views()[2].page).activeFocus) return win.later("the first group keeps one tab and the new composer has the keyboard");
            // A mirrored window first: the grid is mirrored, so the screen's RIGHT of the third group (at the left) is the
            // second one, and Ctrl+Alt+Right moves the tab there (the keys by direction act on the screen); Left from
            // the second group, now the last in the order, makes a new group again.
            win.LayoutMirroring.enabled = true;
            win.LayoutMirroring.childrenInherit = true;
            win.next("gk-m1");
            return;
        case "gk-m1":
            if (!win.workbench.gridMirrored) return win.later("the workbench is mirrored");
            win.keyWith(Qt.Key_Right, Qt.ControlModifier | Qt.AltModifier);
            win.next("gk-m2");
            return;
        case "gk-m2":
            if (App.layout.groupCount !== 2 || !win.ready(2) || !win.same(win.convs(win.views()[1]), [win.second, win.third])) return win.later("mirrored: Ctrl+Alt+Right moves the tab to the group at the screen's right (the second): " + JSON.stringify(win.views().map(v => win.convs(v))));
            // Right again: the tab goes into the FIRST group (the lower slot) while its own group keeps a tab. The
            // layout once asked the source to show the chat there before its old pane let it go, the source refused,
            // and the tab was closed (lead, L9a: `Layout::track` orders the shows).
            win.keyWith(Qt.Key_Right, Qt.ControlModifier | Qt.AltModifier);
            win.next("gk-m2b");
            return;
        case "gk-m2b":
            if (App.layout.groupCount !== 2 || !win.ready(2) || !win.same(win.convs(win.views()[0]), [win.first, win.third]) || !win.same(win.convs(win.views()[1]), [win.second])) return win.later("mirrored: Ctrl+Alt+Right moves the tab into the first group, nothing is lost: " + JSON.stringify(win.views().map(v => win.convs(v))));
            if (win.shownConv(win.views()[0]) !== win.third || App.layout.focusedGroup !== win.views()[0].groupId || App.timeline.conversationId !== win.third) return win.later("the moved tab is shown and focused in the first group");
            win.keyWith(Qt.Key_Left, Qt.ControlModifier | Qt.AltModifier);
            win.next("gk-m2c");
            return;
        case "gk-m2c":
            if (App.layout.groupCount !== 2 || !win.ready(2) || !win.same(win.convs(win.views()[0]), [win.first]) || !win.same(win.convs(win.views()[1]), [win.second, win.third])) return win.later("mirrored: Ctrl+Alt+Left moves it back to the second group: " + JSON.stringify(win.views().map(v => win.convs(v))));
            win.keyWith(Qt.Key_Left, Qt.ControlModifier | Qt.AltModifier);
            win.next("gk-m3");
            return;
        case "gk-m3":
            if (App.layout.groupCount !== 3 || !win.ready(3) || !win.same(win.convs(win.views()[2]), [win.third])) return win.later("mirrored: Ctrl+Alt+Left from the last group at the screen's left makes a new group: " + JSON.stringify(win.views().map(v => win.convs(v))));
            win.LayoutMirroring.enabled = false;
            win.next("gk-m4");
            return;
        case "gk-m4":
            if (win.workbench.gridMirrored) return win.later("the window is not mirrored");
            // Ctrl+Alt+Left: the tab moves to the end of the previous group; the emptied group goes.
            win.keyWith(Qt.Key_Left, Qt.ControlModifier | Qt.AltModifier);
            win.next("gk-left");
            return;
        case "gk-left":
            if (App.layout.groupCount !== 2 || !win.ready(2)) return win.later("the tab left its group, which went");
            if (!win.same(win.convs(win.views()[1]), [win.second, win.third]) || win.shownConv(win.views()[1]) !== win.third) return win.fail("the tab is at the end of the second group: " + JSON.stringify(win.convs(win.views()[1])));
            if (App.layout.focusedGroup !== win.views()[1].groupId) return win.fail("the tab follows the focus");
            // From the last group Right makes a new group at its right.
            win.keyWith(Qt.Key_Right, Qt.ControlModifier | Qt.AltModifier);
            win.next("gk-right");
            return;
        case "gk-right":
            if (App.layout.groupCount !== 3 || !win.ready(3)) return win.later("Ctrl+Alt+Right from the last group makes a new one");
            if (win.shownConv(win.views()[2]) !== win.third || App.layout.focusedGroup !== win.views()[2].groupId) return win.fail("the tab is in the new group and focused");
            win.keyWith(Qt.Key_1, Qt.ControlModifier);
            win.next("gk-first");
            return;
        case "gk-first":
            if (App.layout.focusedGroup !== win.views()[0].groupId) return win.later("Ctrl+1");
            // From the first group Left does nothing.
            win.keyWith(Qt.Key_Left, Qt.ControlModifier | Qt.AltModifier);
            win.next("gk-left-none");
            return;
        case "gk-left-none":
            win.waits += 1;
            if (win.waits < 10) return;
            if (App.layout.groupCount !== 3 || win.tabs(win.views()[0]).length !== 1) return win.fail("Ctrl+Alt+Left from the first group did nothing");
            win.keyWith(Qt.Key_3, Qt.ControlModifier);
            win.next("gk-third");
            return;
        case "gk-third":
            if (App.layout.focusedGroup !== win.views()[2].groupId) return win.later("Ctrl+3");
            win.keyWith(Qt.Key_Left, Qt.ControlModifier | Qt.AltModifier);
            win.next("gk-back2");
            return;
        case "gk-back2":
            if (App.layout.groupCount !== 2 || !win.same(win.convs(win.views()[1]), [win.second, win.third]) || !win.ready(2)) return win.later("the tab is back in the second group");
            win.keyWith(Qt.Key_PageUp, Qt.ControlModifier | Qt.ShiftModifier);
            win.next("gk-row-left");
            return;
        case "gk-row-left":
            if (!win.same(win.convs(win.views()[1]), [win.third, win.second])) return win.later("Ctrl+Shift+PgUp moves the tab one place left: " + JSON.stringify(win.convs(win.views()[1])));
            if (win.shownConv(win.views()[1]) !== win.third || !win.area(win.views()[1].page).activeFocus) return win.later("it stays shown and the composer has the keyboard");
            win.keyWith(Qt.Key_PageUp, Qt.ControlModifier | Qt.ShiftModifier);
            win.next("gk-row-end");
            return;
        case "gk-row-end":
            win.waits += 1;
            if (win.waits < 10) return;
            if (!win.same(win.convs(win.views()[1]), [win.third, win.second])) return win.fail("the first place has no place before it");
            win.keyWith(Qt.Key_PageDown, Qt.ControlModifier | Qt.ShiftModifier);
            win.next("gk-row-right");
            return;
        case "gk-row-right":
            if (!win.same(win.convs(win.views()[1]), [win.second, win.third])) return win.later("Ctrl+Shift+PgDn moves it one place right: " + JSON.stringify(win.convs(win.views()[1])));
            win.keyWith(Qt.Key_Backslash, Qt.ControlModifier);
            win.next("gk-side");
            return;
        case "gk-side":
            if (!win.choosingBeside) return win.later("Ctrl+\\ starts the chooser as F3 does");
            if (!win.lp().conversations.activeFocus) return win.later("the keyboard is on the list");
            win.keyWith(Qt.Key_F3, Qt.NoModifier);
            win.next("gk-side-end");
            return;
        case "gk-side-end":
            if (win.choosingBeside) return win.later("F3 ends the chooser");
            return win.done();

        // ---- close-keys ----
        case "ck-open":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.first, false, "focused");
            App.layout.openChat(win.second, false, "focused");
            App.layout.openChat(win.third, false, "focused");
            win.next("ck-three");
            return;
        case "ck-three":
            if (!win.ready(1) || win.tabs(left).length !== 3 || win.shownConv(left) !== win.third) return win.later("three tabs, the third shown");
            win.click(win.area(left.page), 10, 10);
            win.next("ck-w");
            return;
        case "ck-w":
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            win.keyWith(Qt.Key_W, Qt.ControlModifier);
            win.next("ck-closed");
            return;
        case "ck-closed":
            if (win.tabs(left).length !== 2 || win.shownConv(left) !== win.second) return win.later("Ctrl+W closes the active tab, the most recent one shows: " + win.shownConv(left) + ", tabs " + win.tabs(left).length + ", keys " + win.keysActive + ", focus " + win.activeFocusItem + ", workbench " + win.workbench);
            if (!win.area(left.page).activeFocus || left.page.chatModel.conversationId !== win.second) return win.later("the composer of the tab that became active has the keyboard");
            win.keyWith(Qt.Key_T, Qt.ControlModifier | Qt.ShiftModifier);
            win.next("ck-reopened");
            return;
        case "ck-reopened":
            if (!win.same(win.convs(left), [win.first, win.second, win.third]) || win.shownConv(left) !== win.third) return win.later("Ctrl+Shift+T brings the tab back in its place: " + JSON.stringify(win.convs(left)));
            if (!win.area(left.page).activeFocus) return win.later("the composer has the keyboard");
            win.keyWith(Qt.Key_W, Qt.ControlModifier);
            win.next("ck-w2");
            return;
        case "ck-w2":
            if (win.tabs(left).length !== 2) return win.later("the second close");
            win.keyWith(Qt.Key_W, Qt.ControlModifier);
            win.next("ck-w3");
            return;
        case "ck-w3":
            if (win.tabs(left).length !== 1) return win.later("the third close");
            win.keyWith(Qt.Key_W, Qt.ControlModifier);
            win.next("ck-none");
            return;
        case "ck-none":
            if (App.timeline.conversationId !== 0 || !win.lp().conversations.activeFocus) return win.later("the last tab closed, the keyboard is on the list");
            if (win.closeSeen) return win.fail("the window closed with a tab open");
            win.keyWith(Qt.Key_W, Qt.ControlModifier);
            win.next("ck-window");
            return;
        case "ck-window":
            if (!win.closeSeen) return win.later("Ctrl+W with no tab open closes the window");
            return win.done();

        // ---- unread ----
        case "un-open":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.timerConv, false, "focused");
            win.next("un-2");
            return;
        case "un-2":
            if (win.tabFor(left, win.timerConv) === null || win.shownConv(left) !== win.timerConv) return win.later("the timer chat is shown");
            App.layout.openChat(win.first, false, "focused");
            win.next("un-3");
            return;
        case "un-3": {
            if (win.shownConv(left) !== win.first || !win.ready(1)) return win.later("the first chat is shown again");
            const t = win.tabFor(left, win.timerConv);
            if (t.model.unread <= 0) return win.later("an arrival shows as the tab's unread count");
            win.click(t, t.width * 0.4, 10);
            win.next("un-4");
            return;
        }
        case "un-4":
            if (win.shownConv(left) !== win.timerConv || win.tabFor(left, win.timerConv).model.unread !== 0) return win.later("activating the tab in the focused group reads it");
            App.layout.openChat(win.third, false, "beside");
            win.lastUnread = 0;
            win.next("un-5");
            return;
        case "un-5": {
            if (!win.ready(2) || App.layout.focusedGroup !== right.groupId || win.shownConv(left) !== win.timerConv) return win.later("the timer chat is shown in the group that is not focused");
            const u = win.tabFor(left, win.timerConv).model.unread;
            if (u < win.lastUnread) return win.fail("the shown tab of a NOT focused group was read: " + win.lastUnread + " -> " + u);
            win.lastUnread = u;
            if (u < 2) return win.later("arrivals stay unread there");
            const t = win.tabFor(left, win.timerConv);
            win.click(t, t.width * 0.4, 10);
            win.next("un-6");
            return;
        }
        case "un-6":
            if (App.layout.focusedGroup !== left.groupId || win.tabFor(left, win.timerConv).model.unread !== 0) return win.later("focusing the group reads its shown chat");
            return win.done();

        // ---- settings (L7a) ----
        case "st-open":
            if (!win.ready(1)) return win.later("the first chat");
            App.layout.openChat(win.first, false, "focused");
            App.layout.openChat(win.second, false, "focused");
            win.next("st-two");
            return;
        case "st-two":
            if (!win.ready(1) || win.tabs(left).length !== 2 || win.shownConv(left) !== win.second) return win.later("two tabs, the second shown");
            if (win.settingsPage !== null) return win.fail("the Settings page is made on first use");
            win.openSettings();
            win.next("st-shown");
            return;
        case "st-shown": {
            const ts = win.tabs(left);
            if (ts.length !== 3 || !win.same(ts.map(t => t.model.kind), ["chat", "chat", "settings"])) return win.later("a Settings tab after the active one: " + JSON.stringify(ts.map(t => t.model.kind)));
            const t = ts[2];
            if (t.model.preview || !t.model.active || t.model.unread !== 0) return win.fail("the Settings tab is pinned, shown, with no unread count");
            if (win.titleOf(t).text !== "Settings" || win.titleOf(t).font.italic === true) return win.fail("its title is Settings, upright");
            if (win.closeOf(t) === null) return win.fail("it has the close cross");
            if (!win.settingsOpen || !win.settingsPage.visible || win.settingsPage.parent !== left.settingsHost) return win.later("the page stands in the group's page area");
            if (win.pageStack.depth > 2 || win.inStack(win.settingsPage)) return win.fail("Settings is not a page of the stack");
            if (win.chatShown || win.chatKeys || left.page.visible) return win.fail("a chat hidden behind Settings is not shown, read or acted on");
            if (left.statusLine.visible) return win.fail("no status line under the tab row for Settings");
            if (!win.within(win.activeFocusItem, win.settingsPage)) return win.later("the keyboard is on the page");
            if (win.shownConv(left) !== 0) return win.fail("no chat is the shown tab");
            win.click(win.tabFor(left, win.first), 10, 10);
            win.next("st-chat");
            return;
        }
        case "st-chat":
            if (win.shownConv(left) !== win.first || win.settingsOpen || win.settingsPage.visible || !left.page.visible) return win.later("the chat tab shows again, the page is hidden");
            if (!win.chatShown) return win.later("the chat is shown again");
            win.click(win.find(win.contentItem, c => c.objectName === "side-settings"), 8, 8);
            win.next("st-strip");
            return;
        case "st-strip":
            if (!win.settingsOpen) return win.later("the strip's button shows Settings");
            if (win.tabs(left).filter(t => t.model.kind === "settings").length !== 1 || win.tabs(left).length !== 3) return win.fail("the same tab, no second");
            win.click(win.tabFor(left, win.first), 10, 10);
            win.next("st-chat2");
            return;
        case "st-chat2":
            if (win.settingsOpen || win.shownConv(left) !== win.first) return win.later("a chat tab shown");
            win.keyWith(Qt.Key_Comma, Qt.ControlModifier);
            win.next("st-key");
            return;
        case "st-key":
            if (!win.settingsOpen) return win.later("Ctrl+, shows Settings");
            if (win.tabs(left).length !== 3) return win.fail("Ctrl+, made a second tab: " + win.tabs(left).length);
            App.layout.openChat(win.third, false, "beside");
            win.next("st-two-groups");
            return;
        case "st-two-groups":
            if (win.views().length !== 2) return win.later("two groups");
            if (App.layout.focusedGroup !== right.groupId) return win.later("the new group is focused");
            win.click(win.tabFor(left, win.first), 10, 10);
            win.next("st-left");
            return;
        case "st-left":
            if (App.layout.focusedGroup !== left.groupId || win.shownConv(left) !== win.first) return win.later("the left group shows its chat");
            App.layout.focus(right.groupId);
            win.next("st-right");
            return;
        case "st-right":
            if (App.layout.focusedGroup !== right.groupId) return win.later("the right group is focused");
            win.openSettings();
            win.next("st-where");
            return;
        case "st-where":
            if (App.layout.focusedGroup !== left.groupId || !left.settingsShown || !win.settingsOpen) return win.later("Settings is shown where it stands and its group is focused");
            if (win.tabs(right).some(t => t.model.kind === "settings")) return win.fail("no Settings tab in the other group");
            // The other group's composer is whole (field, attach and emoji buttons laid out) while Settings stands beside it.
            const box = win.find(right.page, c => c.objectName === "fieldBox");
            const attach = win.find(right.page, c => c.objectName === "attachButton");
            if (box === null || attach === null || !box.visible || box.width < 50 || !attach.visible || attach.width < 10) return win.later("the other group's composer is laid out: " + [box ? box.visible + "/" + box.width : "none", attach ? attach.visible + "/" + attach.width : "none", right.page.composer.canAttach, right.page.open, right.height].join(" "));
            win.find(win.settingsPage, i => i.objectName === "about-app").clicked();
            win.next("st-about");
            return;
        case "st-about": {
            const about = win.settingsPage.about;
            if (about === null || !about.visible || win.settingsPage.visible || about.parent !== left.settingsHost) return win.later("About shows in the tab's page area");
            if (win.settingsPage.actions.length !== 1 || !win.settingsPage.actions[0].visible) return win.fail("a Back action in the group's toolbar");
            win.keyWith(Qt.Key_Left, Qt.AltModifier);
            win.next("st-back1");
            return;
        }
        case "st-back1":
            if (win.settingsPage.about !== null || !win.settingsPage.visible) return win.later("Alt+Left goes back to Settings");
            win.find(win.settingsPage, i => i.objectName === "about-app").clicked();
            win.next("st-about2");
            return;
        case "st-about2":
            if (win.settingsPage.about === null || !win.settingsPage.about.visible) return win.later("About again");
            win.settingsPage.about.forceActiveFocus();
            win.key(Qt.Key_Escape);
            win.next("st-back2");
            return;
        case "st-back2":
            if (win.settingsPage.about !== null || !win.settingsPage.visible) return win.later("Escape goes back to Settings");
            win.find(win.settingsPage, i => i.objectName === "about-app").clicked();
            win.next("st-about3");
            return;
        case "st-about3":
            if (win.settingsPage.about === null) return win.later("About a third time");
            win.click(win.tabFor(left, win.first), 10, 10);
            win.next("st-leave");
            return;
        case "st-leave":
            if (win.settingsOpen || win.shownConv(left) !== win.first) return win.later("leaving the tab");
            if (win.settingsPage.about !== null) return win.later("leaving the tab closes About");
            win.openSettings();
            win.next("st-back3");
            return;
        case "st-back3":
            if (!win.settingsOpen || win.settingsPage.about !== null || !win.settingsPage.visible) return win.later("coming back shows Settings, not About");
            win.click(win.closeOf(win.tabs(left).find(t => t.model.kind === "settings")), 5, 5);
            win.next("st-closed");
            return;
        case "st-closed":
            if (win.tabs(left).some(t => t.model.kind === "settings")) return win.later("the cross closes the tab");
            if (win.settingsPage.visible || !left.page.visible) return win.fail("the page is hidden, the chat page back");
            if (!win.area(left.page).activeFocus) return win.later("the composer of the tab that became active has the keyboard");
            win.openSettings();
            win.next("st-w");
            return;
        case "st-w":
            if (!win.settingsOpen || !win.within(win.activeFocusItem, win.settingsPage)) return win.later("Settings again, the keyboard on it");
            win.keyWith(Qt.Key_W, Qt.ControlModifier);
            win.next("st-w-done");
            return;
        case "st-w-done":
            if (win.tabs(left).some(t => t.model.kind === "settings") || win.settingsOpen) return win.later("Ctrl+W closes the Settings tab");
            if (!win.area(left.page).activeFocus) return win.later("the keyboard is in the tab that became active");
            win.openSettings();
            win.next("st-narrow");
            return;
        case "st-narrow":
            if (!win.settingsOpen) return win.later("Settings before the narrow form");
            win.width = 600;
            win.next("st-narrow2");
            return;
        case "st-narrow2": {
            const v = win.workbench.focusedGroup();
            if (win.wideScreen || v === null || !v.narrow || !win.settingsOpen) return win.later("the narrow window shows Settings");
            const kinds = [];
            for (let i = 0; i < v.tabButtons.count; ++i) kinds.push(v.tabButtons.itemAt(i)?.model.kind);
            if (kinds.indexOf("settings") < 0 || !v.backButton.visible) return win.later("Settings is a tab of the all-tabs row: " + JSON.stringify(kinds));
            v.backButton.clicked();
            win.next("st-list");
            return;
        }
        case "st-list":
            if (win.pageStack.lastItem !== win.lp()) return win.later("Back goes to the list");
            return win.done();

        // ---- details (L7b) ----
        case "dt-open":
            App.layout.openChat(DET_PERSON, true, "focused");
            win.next("dt-header");
            return;
        case "dt-header": {
            if (!win.ready(1) || win.activeKind(left) !== "chat") return win.later("the person's chat as a preview");
            if (!win.same(win.tabs(left).map(t => t.model.preview), [true])) return win.fail("the chat opens as a preview tab");
            const h = left.page.shownHeader();
            if (h === null || App.layout.hasDetails) return win.later("the header");
            win.click(h, h.width / 2, h.height / 2);
            win.next("dt-shown");
            return;
        }
        case "dt-shown": {
            if (win.kinds(left).length !== 2 || win.activeKind(left) !== "person") return win.later("a person tab after the chat's: " + JSON.stringify(win.kinds(left)));
            const ts = win.tabs(left);
            if (ts[0].model.preview || !ts[1].model.preview || !ts[1].model.active) return win.fail("the chat's tab is pinned first, the page is the preview");
            const p = win.details.panel;
            if (p === null || !p.loaded || p.parent !== left.detailsHost || !p.visible) return win.later("the page fills the group's page area");
            if (win.titleOf(ts[1]).text !== App.person.name || App.person.name === "") return win.fail("the tab is titled with the person's name");
            if (win.titleOf(ts[1]).font.italic !== true) return win.fail("the preview title is italic");
            if (left.page.visible || win.chatShown || win.chatKeys) return win.fail("the chat behind the page is not shown, read or acted on");
            if (!win.within(win.activeFocusItem, p)) return win.later("the keyboard is on the page");
            if (win.detailsCount() !== 1) return win.fail("one details tab");
            // The two tabs stand side by side in the row (the page after its chat), neither on top of the other.
            if (!(ts[1].x >= ts[0].x + ts[0].width - 1) || ts[0].width < 20 || ts[1].width < 20) return win.later("the tabs side by side: " + ts[0].x + "+" + ts[0].width + " " + ts[1].x + "+" + ts[1].width);
            win.keyWith(Qt.Key_Left, Qt.AltModifier);
            win.next("dt-back");
            return;
        }
        case "dt-back":
            if (App.layout.hasDetails || win.kinds(left).length !== 1 || win.activeKind(left) !== "chat") return win.later("Back shows the chat and the preview closes: " + JSON.stringify(win.kinds(left)));
            if (!win.chatShown || !left.page.visible || win.details.panel.visible) return win.later("the chat is shown, the page hidden");
            if (!win.within(win.activeFocusItem, left.statusLine)) return win.later("the keyboard is back on the header that opened the page");
            left.page.openDetails();
            win.next("dt-again");
            return;
        case "dt-again": {
            if (win.kinds(left).length !== 2 || win.activeKind(left) !== "person" || !win.details.panel.loaded) return win.later("the page again");
            win.doubleClick(win.tabs(left)[1]);
            win.next("dt-pinned");
            return;
        }
        case "dt-pinned":
            if (win.tabs(left)[1].model.preview) return win.later("a double click pins the details tab");
            win.keyWith(Qt.Key_Left, Qt.AltModifier);
            win.next("dt-stays");
            return;
        case "dt-stays":
            if (win.activeKind(left) !== "chat") return win.later("Back shows the chat");
            if (win.kinds(left).length !== 2 || !App.layout.hasDetails) return win.fail("the pinned tab stays as a tab");
            win.click(win.tabs(left)[1], 10, 10);
            win.next("dt-reshown");
            return;
        case "dt-reshown":
            if (win.activeKind(left) !== "person" || !win.details.panel.visible || !win.details.panel.loaded) return win.later("the pinned tab shows its page again");
            App.layout.closeDetails();
            win.next("dt-closed");
            return;
        case "dt-closed":
            if (App.layout.hasDetails || win.kinds(left).length !== 1) return win.later("the tab closed");
            App.layout.openChat(DET_GROUP, false, "focused");
            win.next("dt-group");
            return;
        case "dt-group": {
            if (!win.ready(1) || win.shownConv(left) !== DET_GROUP) return win.later("the group chat");
            const h = left.page.shownHeader();
            if (h === null) return win.later("the group's header");
            win.click(h, h.width / 2, h.height / 2);
            win.next("dt-group-shown");
            return;
        }
        case "dt-group-shown": {
            if (win.activeKind(left) !== "group" || !win.details.panel.loaded || win.details.panel.level !== "group") return win.later("the group page as a tab");
            const t = win.tabs(left).find(x => x.model.kind === "group");
            if (win.titleOf(t).text !== App.group.name || App.group.name === "") return win.fail("the group page's tab carries the group's name");
            const chatTab = win.tabs(left).find(x => x.model.kind === "chat" && x.model.conversationId === DET_GROUP);
            App.layout.split(chatTab.model.tabId, left.groupId, "right");
            win.next("dt-split");
            return;
        }
        case "dt-split": {
            if (win.views().length !== 2) return win.later("two groups");
            if (!win.ready2() || win.activeKind(left) !== "group" || win.activeKind(right) !== "chat") return win.later("the page in group 1, its chat in group 2");
            if (win.detailsCount() !== 1) return win.fail("one details tab");
            win.who = win.otherMember();
            if (win.who === "") return win.later("a member of the group");
            right.page.openSender(win.who);
            win.next("dt-stacked");
            return;
        }
        case "dt-stacked":
            if (win.details.panel.level !== "person" || !win.same(win.details.panel.levels, ["group", "person"])) return win.later("the sender stacks on the group page: " + JSON.stringify(win.details.panel.levels)+ " origin " + App.layout.detailsOrigin);
            if (win.activeKind(left) !== "group" || win.detailsCount() !== 1 || win.details.panel.parent !== left.detailsHost) return win.fail("the tab stays where it stands");
            if (!win.chatShown && App.layout.focusedGroup === right.groupId) return win.fail("the chat in group 2 is on screen");
            App.layout.openChatInto(DET_PERSON, right.groupId, 1);
            win.next("dt-other");
            return;
        case "dt-other": {
            if (win.shownConv(right) !== DET_PERSON) return win.later("another chat in group 2");
            const h = right.page.shownHeader();
            if (h === null) return win.later("its header");
            win.click(h, h.width / 2, h.height / 2);
            win.next("dt-moved");
            return;
        }
        case "dt-moved": {
            // The page left group 1 (emptied: it goes) and opened in the chat's group, after the chat's tab.
            if (win.views().length !== 1) return win.later("group 1 went with the page: " + win.views().length);
            const only = left;
            if (win.activeKind(only) !== "person" || win.detailsCount() !== 1) return win.later("the page opens in the chat's group, the one details tab: " + JSON.stringify(win.kinds(only)));
            const ks = win.kinds(only);
            if (ks.indexOf("group") >= 0 || ks[ks.indexOf("person") - 1] !== "chat") return win.fail("the page stands right after its chat's tab: " + JSON.stringify(ks));
            if (win.details.panel.parent !== only.detailsHost || !win.details.panel.loaded) return win.later("the page is in the group's page area");
            win.next("dt-narrow");
            return;
        }
        case "dt-narrow":
            win.width = 600;
            win.next("dt-narrow2");
            return;
        case "dt-narrow2": {
            const v = win.workbench.focusedGroup();
            if (win.wideScreen || v === null || !v.narrow || !v.detailsShown) return win.later("the narrow window shows the page");
            const kinds = [];
            for (let i = 0; i < v.tabButtons.count; ++i) kinds.push(v.tabButtons.itemAt(i)?.model.kind);
            if (kinds.indexOf("person") < 0 || !v.backButton.visible) return win.later("the page is a tab of the all-tabs row: " + JSON.stringify(kinds));
            v.backButton.clicked();
            win.next("dt-narrow3");
            return;
        }
        case "dt-narrow3": {
            const v = win.workbench.focusedGroup();
            if (win.pageStack.lastItem === win.lp()) return win.fail("Back at the bottom level goes to the origin chat, not to the list");
            if (App.layout.hasDetails || v.detailsShown) return win.later("the page left, its chat shown: " + JSON.stringify(win.kinds(v)));
            return win.done();
        }

        // ---- search (L8b) ----
        case "se-open":
            if (!win.ready(1)) return win.later("the first chat");
            win.typeSide("garden");
            win.next("se-typed");
            return;
        case "se-typed": {
            const r = App.searchResults;
            const b = win.sideButton("search-open-tab");
            if (!r.active || !r.answered || r.loading || r.count === 0 || b === null) return win.later("the hits and the Open in Tab button");
            if (App.layout.hasSearch) return win.fail("no Search tab before the click");
            win.click(b, b.width / 2, b.height / 2);
            win.next("se-tab");
            return;
        }
        case "se-tab": {
            if (!App.layout.searchShown) return win.later("the Search tab is shown");
            const ts = win.tabs(left);
            const i = win.kinds(left).indexOf("search");
            if (i < 0 || win.kinds(left).filter(k => k === "search").length !== 1) return win.later("one Search tab: " + JSON.stringify(win.kinds(left)));
            if (ts[i].model.preview || !ts[i].model.active) return win.fail("the Search tab is pinned and shown");
            if (win.titleOf(ts[i]).text !== "Search: garden") return win.later("the tab's title: " + win.titleOf(ts[i]).text);
            const p = win.searchPanel();
            const bad = win.searchIn(left);
            if (bad !== "") return win.later(bad);
            if (p.field.text !== "garden" || p.hits.count === 0) return win.later("the field holds the word and the hits are there");
            if (!p.field.activeFocus) return win.later("the keyboard is in the tab's field: " + win.focusedName());
            if (win.lp().searchField.text !== "" || App.layout.sideView !== "chats") return win.fail("the side field is empty and shows Chats");
            if (win.lp().hitsShown || win.chatShown || left.page.visible) return win.fail("no hits in the side area; the covered chat is not shown or read");
            if (win.find(p, c => c.objectName === "tab-search-chip") !== null && p.chip.visible) return win.fail("no chip without a one-chat search");
            win.first = p.hits.count;
            win.typeSide("gar");
            win.next("se-chats");
            return;
        }
        case "se-chats": {
            const p = win.searchPanel();
            const line = win.sideButton("search-in-tab");
            if (line === null) return win.later("the quiet line and Search in Tab");
            if (win.lp().hitsShown) return win.fail("no hits under the chats");
            if (p.hits.count !== win.first || !App.searchResults.active) return win.fail("the tab's hits stay: " + p.hits.count + " " + win.first);
            if (win.lp().regexButton.visible || win.lp().searchChip.visible) return win.fail("the side field has no .* and no chip while the tab stands");
            win.typeSide("den");
            win.next("se-line");
            return;
        }
        case "se-line": {
            const b = win.sideButton("search-in-tab");
            if (b === null || win.lp().searchField.text !== "garden") return win.later("the word completed in the side field");
            win.searchPanel().field.text = "x";
            win.click(b, b.width / 2, b.height / 2);
            win.next("se-moved");
            return;
        }
        case "se-moved": {
            const p = win.searchPanel();
            if (p.field.text !== "garden" || win.lp().searchField.text !== "" || !App.layout.searchShown) return win.later("the side text moved into the tab and the tab is shown");
            if (p.hits.count === 0 || !App.searchResults.answered || App.searchResults.loading || p.hits.count < 2) return win.later("the hits again");
            const row = p.hits.itemAtIndex(1);
            if (row === null) return win.later("the second hit's row");
            win.who = row.conversationId + ":" + row.message;
            p.hits.currentIndex = 1;
            win.click(row, row.width / 2, row.height / 2);
            win.next("se-hit");
            return;
        }
        case "se-hit": {
            const p = win.searchPanel();
            const at = win.who.split(":");
            if (App.timeline.conversationId !== Number(at[0]) || win.activeKind(left) !== "chat") return win.later("the hit's chat is shown in the focused group");
            if (win.kinds(left).indexOf("search") < 0 || !App.layout.hasSearch) return win.fail("the Search tab stays: " + JSON.stringify(win.kinds(left)));
            if (p.hits.currentIndex !== 1) return win.fail("the tab keeps its current hit");
            if (!win.within(win.activeFocusItem, left.page)) return win.later("the keyboard is in the timeline: " + win.focusedName());
            win.quickTab();
            win.next("se-back");
            return;
        }
        case "se-back": {
            const p = win.searchPanel();
            if (win.activeKind(left) !== "search") return win.later("Ctrl+Tab comes back to the Search tab");
            if (p.hits.currentIndex !== 1 || !App.layout.searchShown) return win.fail("the same hit is current");
            if (win.searchIn(left) !== "") return win.later(win.searchIn(left));
            if (!p.hits.activeFocus) return win.later("the keyboard is back on the hit: " + win.focusedName());
            win.keyWith(Qt.Key_W, Qt.ControlModifier);
            win.next("se-closed");
            return;
        }
        case "se-closed": {
            if (App.layout.hasSearch || win.kinds(left).indexOf("search") >= 0) return win.later("Ctrl+W closed the Search tab: " + win.focusedName() + " " + JSON.stringify(win.kinds(left)) + " " + win.activeKind(left));
            if (win.searchPanel().field.text !== "" || win.searchPanel().visible) return win.fail("nothing of the search stays in the tab");
            if (win.lp().searchField.text !== "") return win.fail("the side field is not given the tab's query");
            win.typeSide("garden");
            win.next("se-side");
            return;
        }
        case "se-side": {
            const r = App.searchResults;
            if (!r.active || !r.answered || r.loading || r.count === 0 || !win.lp().hitsShown) return win.later("the side area searches messages again");
            win.key(Qt.Key_Escape);
            win.next("se-regex1");
            return;
        }
        case "se-regex1": {
            if (win.lp().searchField.text !== "" || App.searchResults.active) return win.later("Escape ended the side search");
            const b = win.lp().regexButton;
            win.click(b, b.width / 2, b.height / 2);
            win.next("se-regex2");
            return;
        }
        case "se-regex2": {
            if (!win.lp().regexOn) return win.later("a real click turned .* on");
            win.lp().searchField.text = "gard.*";
            win.next("se-regex3");
            return;
        }
        case "se-regex3": {
            const r = App.searchResults;
            const b = win.sideButton("search-open-tab");
            if (!r.active || !r.answered || r.loading || r.count === 0 || b === null) return win.later("the pattern's hits");
            win.click(b, b.width / 2, b.height / 2);
            win.next("se-regex4");
            return;
        }
        case "se-regex4": {
            const p = win.searchPanel();
            if (!App.layout.searchShown || p.field.text !== "gard.*" || !p.regexOn || p.hits.count === 0) return win.later("the pattern and .* are carried over");
            if (win.lp().regexOn || win.lp().searchField.text !== "") return win.fail("the side area gave the pattern up");
            if (!p.regexButton.checked) return win.fail("the tab's .* is checked");
            App.layout.openChat(win.second, true, "beside");
            win.next("se-two");
            return;
        }
        case "se-two": {
            if (win.views().length !== 2 || win.views()[1].page.chatModel.loading || !win.views()[1].page.open) return win.later("two groups");
            if (App.layout.searchShown) return win.fail("the focused group shows its chat");
            win.typeSide("garden");
            win.next("se-other");
            return;
        }
        case "se-other": {
            const b = win.sideButton("search-in-tab");
            if (b === null) return win.later("Search in Tab with the tab in the other group");
            win.click(b, b.width / 2, b.height / 2);
            win.next("se-shown");
            return;
        }
        case "se-shown": {
            const n = win.views().map(v => win.kinds(v).filter(k => k === "search").length).reduce((a, b) => a + b, 0);
            const v = win.views().find(g => g.searchShown);
            if (!App.layout.searchShown || v === undefined) return win.later("the tab is shown where it stands");
            if (n !== 1 || v.groupId !== App.layout.focusedGroup || win.searchIn(v) !== "") return win.later("one tab, its group focused: " + n + " " + win.searchIn(v));
            if (win.searchPanel().field.text !== "garden") return win.later("the side text moved into the tab");
            win.width = 600;
            win.next("se-narrow");
            return;
        }
        case "se-narrow": {
            const v = win.workbench.focusedGroup();
            if (win.wideScreen || v === null || !v.narrow || !v.searchShown) return win.later("the narrow window shows the Search tab");
            if (win.searchIn(v) !== "") return win.later(win.searchIn(v));
            v.backButton.clicked();
            win.next("se-narrow-list");
            return;
        }
        case "se-narrow-list":
            if (win.pageStack.lastItem !== win.lp()) return win.later("Back from the Search tab goes to the list");
            win.typeSide("garden");
            win.next("se-narrow-in");
            return;
        case "se-narrow-in": {
            const b = win.sideButton("search-in-tab");
            if (b === null || win.lp().searchField.text !== "garden") return win.later("Search in Tab in the narrow list");
            win.click(b, b.width / 2, b.height / 2);
            win.next("se-narrow-tab");
            return;
        }
        case "se-narrow-tab": {
            const v = win.workbench.focusedGroup();
            const p = win.searchPanel();
            if (win.pageStack.lastItem !== win.workbench || v === null || !v.searchShown) return win.later("Search in Tab shows the tab in the narrow form");
            if (p.hits.count === 0 || App.searchResults.loading || !App.searchResults.answered) return win.later("the hits");
            const row = p.hits.itemAtIndex(0);
            if (row === null) return win.later("the first hit's row");
            // (A click while the page row still slides lands on what is under the pointer then: the list's own rows.)
            if (win.pageStack.columnView.moving) return win.later("the page row rests");
            win.who = row.conversationId + ":" + row.message;
            win.click(row, row.width / 2, row.height / 2);
            win.next("se-narrow-hit");
            return;
        }
        case "se-narrow-hit": {
            const v = win.workbench.focusedGroup();
            if (v === null || win.activeKind(v) !== "chat" || App.timeline.conversationId !== Number(win.who.split(":")[0])) return win.later("the hit's chat: " + win.who + " shown " + App.timeline.conversationId + " " + (v === null ? "-" : win.activeKind(v) + " " + JSON.stringify(win.kinds(v))));
            v.backButton.clicked();
            win.next("se-narrow-back");
            return;
        }
        case "se-narrow-back": {
            const v = win.workbench.focusedGroup();
            const p = win.searchPanel();
            if (win.pageStack.lastItem === win.lp()) return win.fail("Back from a hit's chat goes to the Search tab, not to the list");
            if (v === null || !v.searchShown) return win.later("Back shows the Search tab");
            if (p.hits.currentIndex !== 0 || !p.hits.activeFocus) return win.later("the keyboard is back on the hit: " + win.focusedName());
            return win.done();
        }

        // ---- viewer (L8a) ----
        case "vw-open":
            App.layout.openChat(MEDIA_CONV, true, "focused");
            win.next("vw-photo");
            return;
        case "vw-photo": {
            if (!win.ready(1) || win.activeKind(left) !== "chat") return win.later("the media chat");
            win.photo = App.findMessage("photo");
            const b = win.picBlock(win.photo > 0 ? win.delegateOf(left.page, win.photo) : null);
            if (b === null || !b.local || !b.shown || b.mediaAction !== "view") return win.later("the photo is downloaded and shown");
            if (!win.same(win.tabs(left).map(t => t.model.preview), [true])) return win.fail("the chat opens as a preview tab");
            win.viewersBefore = win.viewersOpened;
            if (!win.clickPicture(b, left.page)) return win.later("the photo inside the timeline");
            win.next("vw-opened");
            return;
        }
        case "vw-opened": {
            if (win.viewersOpened === win.viewersBefore || !App.layout.viewerShown) return win.later("a click on the picture opens the viewer tab");
            if (win.viewersOpened !== win.viewersBefore + 1) return win.fail("one click opened " + (win.viewersOpened - win.viewersBefore) + " viewers");
            const ts = win.tabs(left);
            if (!win.same(win.kinds(left), ["chat", "viewer"])) return win.later("a viewer tab after the chat's: " + JSON.stringify(win.kinds(left)));
            if (ts[0].model.preview || !ts[1].model.preview || !ts[1].model.active) return win.fail("the chat's tab is pinned first, the viewer is the preview");
            if (win.titleOf(ts[1]).text !== "Picture" || win.titleOf(ts[1]).font.italic !== true) return win.fail("the tab is titled Picture, in italics: " + win.titleOf(ts[1]).text);
            const icon = win.find(ts[1], c => c.objectName === "tabIcon");
            if (icon === null || !icon.visible || icon.source.toString() !== "image-x-generic") return win.fail("the tab shows the picture icon");
            if (win.tabs(left)[0].x + win.tabs(left)[0].width > ts[1].x + 1) return win.later("the tabs side by side");
            const v = win.imageViewer;
            if (v === null || !v.shown) return win.later("the viewer shows the picture");
            const bad = win.viewerIn(left);
            if (bad !== "") return win.later(bad);
            if (left.page.visible || win.chatShown || win.chatKeys) return win.fail("the chat behind the viewer is not shown, read or acted on");
            if (!left.viewerShown || win.viewerTab.full) return win.fail("the viewer is in the tab, not in Full Window");
            win.vgeo = win.rectIn(left.viewerHost);
            win.key(Qt.Key_Escape);
            win.next("vw-esc");
            return;
        }
        case "vw-esc": {
            if (!win.same(win.kinds(left), ["chat"]) || win.imageViewer !== null) return win.later("Escape shows the chat and the viewer tab is gone: " + JSON.stringify(win.kinds(left)));
            if (!left.page.visible || !win.chatShown) return win.later("the chat is shown");
            if (!win.within(win.activeFocusItem, left.page)) return win.later("the keyboard is back in the chat: " + win.focusedName());
            if (App.layout.hasViewer || win.viewerTab.item !== null) return win.fail("no viewer is left");
            // Ctrl+Shift+T never brings a viewer back.
            win.keyWith(Qt.Key_T, Qt.ControlModifier | Qt.ShiftModifier);
            win.next("vw-reopen");
            return;
        }
        case "vw-reopen": {
            if (win.waits < 8) return win.later("the key settles");
            if (App.layout.hasViewer || !win.same(win.kinds(left), ["chat"])) return win.fail("Ctrl+Shift+T brought a viewer back: " + JSON.stringify(win.kinds(left)));
            const b = win.picBlock(win.delegateOf(left.page, win.photo));
            if (b === null || !win.clickPicture(b, left.page)) return win.later("the photo again");
            win.viewersBefore = win.viewersOpened;
            win.next("vw-open2");
            return;
        }
        case "vw-open2": {
            const bad = win.viewerIn(left);
            if (!App.layout.viewerShown || win.imageViewer === null || !win.imageViewer.shown || bad !== "") return win.later("the viewer in the tab: " + bad);
            win.key(Qt.Key_F11);
            win.next("vw-full");
            return;
        }
        case "vw-full": {
            const v = win.imageViewer;
            if (!win.viewerTab.full) return win.later("F11 lifts the viewer");
            const w = win.rectIn(win.contentItem);
            if (v.parent !== win.viewerTab.fullHost || !win.same(win.rectIn(v), w) || !v.visible || !v.fullWindow) return win.later("the viewer covers the whole window: " + JSON.stringify(win.rectIn(v)) + " in " + JSON.stringify(w));
            if (!win.viewerTab.inside(win.activeFocusItem, v)) return win.later("the keyboard stays in the viewer");
            const full = win.find(v, c => c.objectName === "viewerFullWindow");
            if (full === null || full.icon.name !== "view-restore") return win.fail("the button offers to leave Full Window");
            // A real click where a conversation row lies under the viewer (the list beside the grid) opens nothing.
            const row = win.rowOfConversation(win.second);
            if (row === null) return win.later("a row under the viewer");
            const at = row.mapToItem(null, row.width / 2, row.height / 2);
            win.viewersBefore = App.layout.groupCount * 100 + win.tabs(left).length;
            win.clickWin(at.x, at.y);
            win.next("vw-fullclick");
            return;
        }
        case "vw-fullclick": {
            if (win.waits < 12) return win.later("the click settles");
            // The click lies beside the picture: it steps out of Full Window (the viewer's own rule) and reaches nothing
            // under it: no chat opened, no tab changed.
            if (App.layout.groupCount * 100 + win.tabs(left).length !== win.viewersBefore || !win.same(win.kinds(left), ["chat", "viewer"])) return win.fail("a click on the Full Window viewer reached the list under it: " + JSON.stringify(win.kinds(left)));
            if (win.viewerTab.full) return win.fail("a click beside the picture stays in Full Window");
            if (win.viewerIn(left) !== "") return win.later("the viewer is back in its tab: " + win.viewerIn(left));
            win.key(Qt.Key_F11);
            win.next("vw-full2");
            return;
        }
        case "vw-full2": {
            if (!win.viewerTab.full) return win.later("F11 lifts the viewer again");
            win.key(Qt.Key_F11);
            win.next("vw-fullf11");
            return;
        }
        case "vw-fullf11": {
            if (win.viewerTab.full) return win.later("F11 again puts it back");
            win.key(Qt.Key_F11);
            win.next("vw-full3");
            return;
        }
        case "vw-full3": {
            if (!win.viewerTab.full) return win.later("F11 lifts the viewer a third time");
            win.key(Qt.Key_Escape);
            win.next("vw-fullback");
            return;
        }
        case "vw-fullback": {
            if (win.viewerTab.full) return win.later("Escape leaves Full Window");
            const bad = win.viewerIn(left);
            if (bad !== "" || !win.same(win.rectIn(left.viewerHost), win.vgeo) || win.imageViewer.fullWindow) return win.later("the viewer is back in its tab: " + bad);
            if (!win.same(win.kinds(left), ["chat", "viewer"])) return win.fail("Full Window's Escape leaves the tab alone");
            win.key(Qt.Key_Escape);
            win.next("vw-esc2");
            return;
        }
        case "vw-esc2": {
            if (!win.same(win.kinds(left), ["chat"]) || win.imageViewer !== null || win.viewerTab.full) return win.later("the second Escape goes to the chat: " + JSON.stringify(win.kinds(left)));
            const b = win.picBlock(win.delegateOf(left.page, win.photo));
            if (b === null || !win.clickPicture(b, left.page)) return win.later("the photo for the pin");
            win.next("vw-pin");
            return;
        }
        case "vw-pin": {
            if (!win.same(win.kinds(left), ["chat", "viewer"]) || !App.layout.viewerShown) return win.later("the viewer tab");
            win.doubleClick(win.tabs(left)[1]);
            win.next("vw-pinned");
            return;
        }
        case "vw-pinned": {
            if (win.tabs(left)[1].model.preview) {
                if (win.waits % 20 === 5) win.doubleClick(win.tabs(left)[1]);
                return win.later("a double click pins the viewer tab");
            }
            win.keyWith(Qt.Key_Escape, Qt.NoModifier);
            win.next("vw-stays");
            return;
        }
        case "vw-stays": {
            if (win.activeKind(left) !== "chat") return win.later("Escape shows the chat");
            if (!win.same(win.kinds(left), ["chat", "viewer"]) || !App.layout.hasViewer) return win.fail("a pinned viewer tab stays after Escape: " + JSON.stringify(win.kinds(left)));
            if (win.imageViewer === null || win.imageViewer.visible) return win.fail("the pinned viewer is kept, hidden");
            const t = win.tabs(left)[1];
            win.click(t, t.width * 0.3, t.height / 2);
            win.next("vw-again");
            return;
        }
        case "vw-again": {
            const bad = win.viewerIn(left);
            if (win.activeKind(left) !== "viewer" || bad !== "") return win.later("a click on the pinned tab shows the viewer: " + bad);
            const x = win.closeOf(win.tabs(left)[1]);
            win.click(x, x.width / 2, x.height / 2);
            win.next("vw-closed");
            return;
        }
        case "vw-closed": {
            if (App.layout.hasViewer || win.imageViewer !== null || win.viewerTab.item !== null) return win.later("the cross closes the viewer tab");
            if (!win.same(win.kinds(left), ["chat"])) return win.fail("only the chat is left: " + JSON.stringify(win.kinds(left)));
            App.layout.openChat(ALBUMS_CONV, false, "beside");
            win.next("vw-two");
            return;
        }
        case "vw-two": {
            if (!win.ready(2)) return win.later("two groups");
            const b = win.picBlock(win.delegateOf(left.page, win.photo));
            if (b === null || !win.clickPicture(b, left.page)) return win.later("the photo in group 1");
            win.next("vw-g1");
            return;
        }
        case "vw-g1": {
            if (!App.layout.viewerShown || win.activeKind(left) !== "viewer") return win.later("the viewer tab in group 1");
            // An open from group 2: the viewer tab of group 1 closes, the new one stands in group 2.
            App.layout.focus(right.groupId);
            win.next("vw-g2");
            return;
        }
        case "vw-g2": {
            const album = App.findMessage("album");
            if (App.timeline.conversationId !== ALBUMS_CONV || album <= 0) return win.later("the albums chat is the focused one");
            if (!right.page.timeline.albumFor(album, 0)) return win.later("the album's tiles");
            win.next("vw-album");
            return;
        }
        case "vw-album": {
            if (win.kinds(left).indexOf("viewer") >= 0 || win.kinds(right).indexOf("viewer") < 0) return win.later("the viewer tab moved to group 2: " + JSON.stringify(win.kinds(left)) + " " + JSON.stringify(win.kinds(right)));
            const n = win.kinds(left).concat(win.kinds(right)).filter(k => k === "viewer").length;
            const ts = win.tabs(right);
            if (n !== 1 || win.activeKind(right) !== "viewer" || win.titleOf(ts[ts.length - 1]).text !== "Album") return win.later("one viewer tab, titled Album: " + n);
            const bad = win.viewerIn(right);
            if (bad !== "") return win.later(bad);
            win.key(Qt.Key_Escape);
            win.next("vw-model");
            return;
        }
        case "vw-model": {
            if (win.activeKind(right) !== "chat" || win.imageViewer !== null) return win.later("Back to the albums chat");
            // A 3D model's bubble (the fixture holds none outside its page `model3d`: this is the block `model3d_ui` builds),
            // put over the second group and clicked for real.
            const at = right.mapToItem(win.contentItem, 40, 120);
            win.bubble = bubbleComponent.createObject(win.contentItem, {
                "x": at.x,
                "y": at.y,
                "z": 500,
                "block": {
                    "type": "image", "attachment": 7, "state": "local", "sticker": false, "animated": false, "kind": "file",
                    "width": 400, "height": 300, "blurhash": "", "placeholderUrl": "", "url": "image://kourier/thumb/7?v=1",
                    "fullUrl": "", "media": false, "label": "", "progress": 0, "save": true, "isModel": true, "modelTint": true,
                    "modelName": "bracket.stl"
                }
            });
            win.next("vw-modelclick");
            return;
        }
        case "vw-modelclick": {
            if (win.bubble.mediaAction !== "model" || win.bubble.picW <= 0) return win.later("the model's bubble: " + win.bubble.mediaAction);
            const at = win.bubble.mapToItem(null, win.bubble.picX + win.bubble.picW / 2, win.bubble.picY + win.bubble.picH / 2);
            win.clickWin(at.x, at.y);
            win.next("vw-modeled");
            return;
        }
        case "vw-modeled": {
            if (win.modelViewer === null || !App.layout.viewerShown) return win.later("a click on the model's bubble opens the viewer tab");
            const ts = win.tabs(right);
            if (win.imageViewer !== null || win.modelViewer.fallback !== win.software) return win.fail("the model viewer, the still on the software backend");
            const n = win.kinds(left).concat(win.kinds(right)).filter(k => k === "viewer").length;
            const t = ts[ts.length - 1];
            if (n !== 1 || t.model.kind !== "viewer" || win.titleOf(t).text.indexOf(".stl") < 0) return win.later("the same one tab, titled with the file's name: " + n + " " + win.titleOf(t).text);
            const icon = win.find(t, c => c.objectName === "tabIcon");
            if (icon === null || icon.source.toString() !== "application-x-model") return win.fail("the tab shows the model icon: " + icon?.source);
            const bad = win.viewerIn(right);
            if (bad !== "") return win.later(bad);
            win.bubble.destroy();
            win.key(Qt.Key_Escape);
            win.next("vw-end");
            return;
        }
        case "vw-end":
            if (App.layout.hasViewer || win.modelViewer !== null) return win.later("Escape closes the model viewer's tab");
            return win.done();

        // ---- restore-tabs ----
        case "rt-wait": {
            if (!win.ready(2)) return win.later("both restored groups");
            const c = n => App.conversationAt(n);
            if (!win.same(win.convs(left), [c(1), c(2), c(3)]) || !win.same(win.convs(right), [c(4), c(5)])) return win.fail("the tab order: " + JSON.stringify(win.convs(left)) + " " + JSON.stringify(win.convs(right)));
            if (win.shownConv(left) !== c(2) || win.shownConv(right) !== c(4)) return win.fail("the shown tabs: " + win.shownConv(left) + " " + win.shownConv(right));
            if (!win.same(win.tabs(left).map(t => t.model.preview), [false, false, true]) || !win.same(win.tabs(right).map(t => t.model.preview), [false, false])) return win.fail("the preview flags");
            if (left.page.chatModel.conversationId !== c(2) || right.page.chatModel.conversationId !== c(4)) return win.fail("the pages show the shown tabs");
            if (App.layout.focusedGroup !== left.groupId || win.accentOf(left) === null || win.accentOf(right) !== null) return win.later("the saved focus (the first group)");
            return win.done();
        }
        }
    }

    Timer {
        interval: 120000
        running: true
        onTriggered: win.fail("timeout")
    }
}
"##;

/// The saved layout of `restore-tabs`: ids 1001 .. 1005 stand for rows 1 .. 5 of the list.
fn seed(case: &str) -> Option<String> {
    if case != "restore-tabs" {
        return None;
    }
    let chat = |n: i64| TabKind::Chat(ConversationId(n));
    let mut l = Layout::default();
    let _ = l.open(chat(1001), How::Pinned, At::Focused);
    let _ = l.open(chat(1002), How::Pinned, At::Focused);
    let _ = l.open(chat(1003), How::Preview, At::Focused);
    let (_, t2) = l.find_kind(&chat(1002)).expect("tab 2");
    let _ = l.activate(t2);
    let _ = l.open(chat(1004), How::Pinned, At::Beside);
    let _ = l.open(chat(1005), How::Pinned, At::Focused);
    let (_, t4) = l.find_kind(&chat(1004)).expect("tab 4");
    let _ = l.activate(t4);
    let (g1, _) = l.find_kind(&chat(1001)).expect("group 1");
    let _ = l.focus(g1);
    let mut text = l.to_saved();
    for n in 1..=5 {
        text = text.replace(&format!("100{n}"), &format!("ROW{n}"));
    }
    Some(text)
}

fn run(case: &str) -> i32 {
    // `<case>-kde`: the case in the app's style (`QApplication`, `org.kde.desktop`, the KDE platform theme).
    let kde = case.ends_with("-kde");
    let case = case.trim_end_matches("-kde");
    let options = FixtureOptions {
        messages_per_conversation: 20,
        arrivals: (case == "unread").then_some(Arrivals {
            count: 90,
            every: Duration::from_secs(1),
            lifetime: None,
        }),
        arrivals_unread: case == "unread",
        // The details case needs a group with members and a person who is in groups.
        group_members: if case == "details" { 12 } else { 0 },
        models: case == "viewer",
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
    let fixture = handle.fixture();
    let conv = |f: Option<ConversationId>| f.map_or(0, |c| c.0).to_string();
    let script = SCRIPT
        .replace(
            "DET_PERSON",
            &conv(fixture.as_ref().and_then(|f| f.person_conversation)),
        )
        .replace(
            "DET_GROUP",
            &conv(fixture.as_ref().and_then(|f| f.group_conversation)),
        )
        .replace(
            "MEDIA_CONV",
            &conv(fixture.as_ref().and_then(|f| f.media_conversation)),
        )
        .replace(
            "ALBUMS_CONV",
            &conv(fixture.as_ref().and_then(|f| f.albums_conversation)),
        )
        .replace("TABS_CASE", case)
        .replace("TIMER_CONV", &timer.to_string());

    cxx_qt::init_crate!(kourier_qt);
    kourier_qt::set_context(UiContext {
        app: handle.clone(),
    });
    kourier_qt::set_options(UiOptions {
        restore_seed: seed(case),
        ..UiOptions::default()
    });
    let mut gui = (!kde).then(QGuiApplication::new);
    let mut widgets = kde.then(QApplication::new);
    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        kourier_qt::install_image_provider(engine.as_mut());
        engine.load_data(
            &QByteArray::from(script.as_str()),
            &QUrl::from("qrc:/qt/qml/app/kourier/qml/tabs_win_ui_test.qml"),
        );
    }
    let code = if kde {
        widgets
            .as_mut()
            .and_then(|qt| qt.as_mut())
            .map_or(1, |qt| qt.exec())
    } else {
        gui.as_mut()
            .and_then(|qt| qt.as_mut())
            .map_or(1, |qt| qt.exec())
    };
    drop(engine);
    kourier_qt::media::set_store(None);
    if code == 0 {
        app.shutdown();
    }
    code
}

fn main() {
    support::answer_list("tabs_win_ui");
    // SAFETY: single-threaded test binary, before the app and Qt start.
    unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    // SAFETY: as above.
    unsafe { std::env::set_var("QT_FORCE_STDERR_LOGGING", "1") };
    if let Ok(case) = std::env::var("KOURIER_TABS_WIN_CASE") {
        std::process::exit(run(&case));
    }
    let exe = std::env::current_exe().expect("the test binary");
    let only = std::env::var("KOURIER_TABS_WIN_ONLY").unwrap_or_default();
    let mut failed = 0;
    for case in [
        "same-page",
        "preview",
        "close",
        "focus-tab",
        "row-keys",
        "tab-keys",
        "group-keys",
        "group-keys-kde",
        "close-keys",
        "unread",
        "settings",
        "details",
        "details-kde",
        "viewer",
        "viewer-kde",
        "search",
        "search-kde",
        "restore-tabs",
    ] {
        if !only.is_empty() && !only.split(',').any(|c| c == case) {
            continue;
        }
        let mut cmd = Command::new(&exe);
        cmd.env("KOURIER_TABS_WIN_CASE", case);
        if case.ends_with("-kde") {
            // The style of the desktop, with a private configuration and nothing of the session's own read or
            // written (`account_actions_ui` `nohover-kde`).
            let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("tabs-win-ui-{}", std::process::id()))
                .join(case);
            for dir in ["config", "data", "cache", "state"] {
                std::fs::create_dir_all(home.join(dir)).expect("a private directory");
            }
            std::fs::write(
                home.join("config/kdeglobals"),
                "[KDE]\nAnimationDurationFactor=1\n",
            )
            .expect("kdeglobals");
            cmd.env("XDG_CONFIG_HOME", home.join("config"))
                .env("XDG_DATA_HOME", home.join("data"))
                .env("XDG_CACHE_HOME", home.join("cache"))
                .env("XDG_STATE_HOME", home.join("state"))
                .env("QT_QPA_PLATFORMTHEME", "kde")
                .env("QT_QUICK_CONTROLS_STYLE", "org.kde.desktop")
                .env("QT_SCALE_FACTOR", "1");
        }
        let out = cmd.output().expect("run a case");
        let said = String::from_utf8_lossy(&out.stderr);
        print!("{}", String::from_utf8_lossy(&out.stdout));
        eprint!("{said}");
        let errors = support::script_errors(&said);
        for line in &errors {
            println!("    script error: {line}");
        }
        if out.status.success() && errors.is_empty() {
            println!("the tabs in the main window: {case} ... ok");
        } else {
            println!(
                "the tabs in the main window: {case} ... FAILED ({})",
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
